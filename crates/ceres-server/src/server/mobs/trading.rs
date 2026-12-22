//! Villager and wandering trader trades (economy trade tables of the behaviour pack, as
//! PowerNukkitX's EntityVillagerV2 and CraftRecipeActionProcessor, LGPL-3.0).
//!
//! - The offers are rolled from the mob's `minecraft:economy_trade_table` the first time someone
//!   trades with it: every tier, each group picks `num_to_select` of its trades; quantities,
//!   `choice` lists (with the `is_mark_variant` filter), `enchant_with_levels`,
//!   `enchant_book_for_trading` (the emerald price follows the enchantment), `set_potion`,
//!   `random_aux_value` and `random_dye` are worked out then. Exploration maps are left out.
//! - Right click: UpdateTrade (offers as network NBT); the client shows the higher tiers locked.
//! - A trade is a `CraftRecipe` with the offer's network id: the server checks the offer is
//!   unlocked and not sold out, takes exactly the wanted items from the two trade slots and gives
//!   the result; the villager gains experience (next tier at 10, 70, 150, 250) and the player gets
//!   3-6 experience when the offer rewards it.
//! - Sold-out offers come back half a day after the last restock.
//! - The offers, tier and experience are saved with the mob (mobs.json).

use super::*;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use ceres_codec::nbt::{self, Flavor, Tag};
use serde_json::{Value, json};

pub(crate) const TRADE_UI: u8 = 0xf6;
/// container ids of the two trade slots in item stack requests, and their slot numbers
pub(crate) const UI_TRADE_INPUT_A: u8 = 47;
pub(crate) const UI_TRADE_INPUT_B: u8 = 48;
pub(crate) const SLOT_TRADE_A: u8 = 4;
pub(crate) const SLOT_TRADE_B: u8 = 5;
const WINDOW_TYPE_TRADING: u8 = 15;
const UPDATE_TRADE: u32 = 0x50;
/// network ids of trade offers start here (crafting recipes use small ids, enchanting 1000000+)
const TRADE_NET_ID_BASE: i32 = 2_000_000;
const TIER_EXP: [u32; 5] = [0, 10, 70, 150, 250];
const RESTOCK_TICKS: u64 = 12_000;

#[derive(Clone, Debug)]
pub(crate) struct Offer {
    pub buy_a: ItemDesc,
    pub buy_b: Option<ItemDesc>,
    pub sell: ItemDesc,
    pub uses: u32,
    pub max_uses: u32,
    /// 0-based tier that unlocks it
    pub tier: u8,
    pub trader_exp: u32,
    pub reward_exp: bool,
    pub price_multiplier: f32,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Trades {
    pub offers: Vec<Offer>,
    /// 0-based current tier
    pub tier: u8,
    pub exp: u32,
    pub restocked: u64,
}

/// What the player's inventory needs to check a trade: (network id, wanted A, wanted B, result,
/// trades still possible).
#[derive(Clone, Debug)]
pub(crate) struct TradeOffer {
    pub net_id: i32,
    pub buy_a: ItemDesc,
    pub buy_b: Option<ItemDesc>,
    pub sell: ItemDesc,
    pub left: u32,
}

fn range_of(v: &Value, default: i32) -> i32 {
    match v {
        Value::Number(n) => n.as_i64().unwrap_or(default as i64) as i32,
        Value::Object(o) => {
            let lo = o.get("min").and_then(|x| x.as_i64()).unwrap_or(default as i64) as i32;
            let hi = o.get("max").and_then(|x| x.as_i64()).unwrap_or(lo as i64) as i32;
            if hi > lo { lo + (rand::random::<u32>() % (hi - lo + 1) as u32) as i32 } else { lo }
        }
        _ => default,
    }
}

/// Potion ids by the names trade tables use ("nightvision", "long_invisibility"...).
fn potion_id(name: &str) -> Option<u32> {
    const NAMES: [&str; 43] = [
        "water", "mundane", "long_mundane", "thick", "awkward", "nightvision", "long_nightvision", "invisibility",
        "long_invisibility", "leaping", "long_leaping", "strong_leaping", "fire_resistance", "long_fire_resistance", "swiftness",
        "long_swiftness", "strong_swiftness", "slowness", "long_slowness", "water_breathing", "long_water_breathing", "healing",
        "strong_healing", "harming", "strong_harming", "poison", "long_poison", "strong_poison", "regeneration", "long_regeneration",
        "strong_regeneration", "strength", "long_strength", "strong_strength", "weakness", "long_weakness", "wither", "turtle_master",
        "long_turtle_master", "strong_turtle_master", "slow_falling", "long_slow_falling", "strong_slowness",
    ];
    let clean = name.trim_start_matches("minecraft:").replace("night_vision", "nightvision");
    NAMES.iter().position(|n| *n == clean).map(|i| i as u32)
}

/// The filters trade tables use on a choice: `is_mark_variant`, `in_overworld`, any_of/all_of.
fn filter_ok(f: &Value, mark: i32) -> bool {
    if let Some(all) = f.get("all_of").and_then(|v| v.as_array()) {
        return all.iter().all(|x| filter_ok(x, mark));
    }
    if let Some(any) = f.get("any_of").and_then(|v| v.as_array()) {
        return any.iter().any(|x| filter_ok(x, mark));
    }
    let neg = matches!(f.get("operator").and_then(|v| v.as_str()), Some("!=" | "not"));
    let r = match f.get("test").and_then(|v| v.as_str()) {
        Some("is_mark_variant") => f.get("value").and_then(|v| v.as_i64()) == Some(mark as i64),
        Some("in_overworld") => f.get("value").and_then(|v| v.as_bool()).unwrap_or(true),
        _ => true,
    };
    r != neg
}

impl Server {
    /// One wanted or given item of a trade, with its functions applied. The extra emeralds an
    /// enchanted book costs are returned too.
    fn trade_item(&self, v: &Value, mark: i32) -> Option<(ItemDesc, i32)> {
        if let Some(choices) = v.get("choice").and_then(|c| c.as_array()) {
            let ok: Vec<&Value> = choices.iter().filter(|c| c.get("filters").is_none_or(|f| filter_ok(f, mark))).collect();
            if ok.is_empty() {
                return None;
            }
            let pick = ok[rand::random::<u32>() as usize % ok.len()];
            // the choice inherits what the outer entry gives (quantity, price multiplier)
            let mut merged = pick.clone();
            if let (Some(m), Some(outer)) = (merged.as_object_mut(), v.as_object()) {
                for (k, x) in outer {
                    if k != "choice" && !m.contains_key(k) {
                        m.insert(k.clone(), x.clone());
                    }
                }
            }
            return self.trade_item(&merged, mark);
        }
        let full = v.get("item")?.as_str()?;
        // "minecraft:banner:1": a data value after the name
        let (name, mut meta) = match full.rsplit_once(':') {
            Some((n, m)) if n.contains(':') && m.chars().all(|c| c.is_ascii_digit()) => (n, m.parse::<u32>().unwrap_or(0)),
            _ => (full, 0),
        };
        let count = range_of(v.get("quantity").unwrap_or(&Value::Null), 1).max(1);
        let mut item = self.simple_item(name, count.min(64) as u16)?;
        let mut extra_cost = 0;
        for f in v.get("functions").and_then(|f| f.as_array()).into_iter().flatten() {
            match f.get("function").and_then(|x| x.as_str()).unwrap_or("") {
                "random_aux_value" => meta = range_of(f.get("values").unwrap_or(&Value::Null), 0).max(0) as u32,
                "random_dye" => meta = rand::random::<u32>() % 16,
                "set_potion" => {
                    if let Some(id) = f.get("id").and_then(|x| x.as_str()).and_then(potion_id) {
                        // tipped arrows count the potions from 1
                        meta = if name.ends_with("arrow") { id + 1 } else { id };
                    }
                }
                "enchant_with_levels" => {
                    let levels = range_of(f.get("levels").unwrap_or(&Value::Null), 5).max(1) as u32;
                    item = self.enchant_with_levels(&item, levels);
                }
                "enchant_book_for_trading" => {
                    let (id, level) = super::super::enchanting::random_book_enchant();
                    if let Some(book) = self.simple_item("minecraft:enchanted_book", 1) {
                        item = book;
                        durability::set_enchant(&mut item, id as i16, level as i16);
                    }
                    let n = |k: &str| f.get(k).and_then(|x| x.as_i64()).unwrap_or(0) as i32;
                    let rnd = |hi: i32| if hi > 0 { (rand::random::<u32>() % (hi as u32 + 1)) as i32 } else { 0 };
                    extra_cost = n("base_cost") + rnd(n("base_random_cost")) + level as i32 * (n("per_level_cost") + rnd(n("per_level_random_cost")));
                }
                "exploration_map" => return None,
                _ => {}
            }
        }
        item.meta = meta;
        Some((item, extra_cost))
    }

    /// Rolls a mob's offers from its trade table.
    fn roll_trades(&self, m: &Mob) -> Option<Trades> {
        let table = m.comps.get("minecraft:economy_trade_table").or_else(|| m.comps.get("minecraft:trade_table"))?;
        let path = table.get("table")?.as_str()?;
        let data = self.mobsys.reg.trading.get(path.trim_start_matches("trading/")).or_else(|| self.mobsys.reg.trading.get(path))?;
        let mark = m.t.mark_variant.unwrap_or(0);
        let mut offers = Vec::new();
        for (ti, tier) in data.get("tiers")?.as_array()?.iter().enumerate() {
            let mut picked: Vec<&Value> = Vec::new();
            fn pick_from<'a>(picked: &mut Vec<&'a Value>, list: &'a [Value], n: usize) {
                let mut pool: Vec<&Value> = list.iter().collect();
                for _ in 0..n.min(pool.len()) {
                    let i = rand::random::<u32>() as usize % pool.len();
                    picked.push(pool.remove(i));
                }
            }
            if let Some(groups) = tier.get("groups").and_then(|g| g.as_array()) {
                for g in groups {
                    let list = g.get("trades").and_then(|t| t.as_array()).map(Vec::as_slice).unwrap_or(&[]);
                    let n = g.get("num_to_select").and_then(|x| x.as_u64()).unwrap_or(list.len() as u64) as usize;
                    pick_from(&mut picked, list, n);
                }
            }
            if let Some(list) = tier.get("trades").and_then(|t| t.as_array()) {
                pick_from(&mut picked, list, list.len());
            }
            for t in picked {
                let gives = t.get("gives").and_then(|g| g.as_array()).and_then(|g| g.first());
                let Some((sell, extra)) = gives.and_then(|g| self.trade_item(g, mark)) else { continue };
                let wants: Vec<&Value> = t.get("wants").and_then(|w| w.as_array()).map(|w| w.iter().collect()).unwrap_or_default();
                let mut buys = Vec::new();
                let mut multiplier = 0.0;
                for (i, w) in wants.iter().take(2).enumerate() {
                    let Some((mut it, _)) = self.trade_item(w, mark) else { continue };
                    if i == 0 {
                        multiplier = w.get("price_multiplier").and_then(|x| x.as_f64()).unwrap_or(0.0) as f32;
                        // an enchanted book's price is in emeralds
                        if extra > 0 && self.stack_name(&it) == "minecraft:emerald" {
                            let base = if w.get("quantity").is_some() { it.count as i32 } else { 0 };
                            it.count = (base + extra).clamp(1, 64) as u16;
                        }
                    }
                    buys.push(it);
                }
                if buys.is_empty() {
                    continue;
                }
                let buy_b = if buys.len() > 1 { Some(buys.remove(1)) } else { None };
                offers.push(Offer {
                    buy_a: buys.remove(0),
                    buy_b,
                    sell,
                    uses: 0,
                    max_uses: t.get("max_uses").and_then(|x| x.as_u64()).unwrap_or(12) as u32,
                    tier: ti.min(4) as u8,
                    trader_exp: t.get("trader_exp").and_then(|x| x.as_u64()).unwrap_or(1) as u32,
                    reward_exp: t.get("reward_exp").and_then(|x| x.as_bool()).unwrap_or(true),
                    price_multiplier: multiplier,
                });
            }
        }
        (!offers.is_empty()).then(|| Trades { offers, tier: 0, exp: 0, restocked: self.ticks })
    }

    /// Item as trade NBT (Name, Count, Damage, Block, tag).
    fn trade_nbt(&self, it: &ItemDesc) -> Tag {
        containers::item_to_vanilla(it, None, &self.gd).unwrap_or_else(|| Tag::Compound(Vec::new()))
    }

    /// The UpdateTrade packet for a player trading with `m`, and the offers their inventory checks.
    fn trade_packet(&self, m: &Mob, window: u8, player_eid: i64) -> Option<(Vec<u8>, Vec<TradeOffer>)> {
        let trades = m.trades.as_ref()?;
        let mut recipes = Vec::new();
        let mut checks = Vec::new();
        for (i, o) in trades.offers.iter().enumerate() {
            let net_id = TRADE_NET_ID_BASE + i as i32;
            let mut fields = vec![
                ("buyA".to_string(), self.trade_nbt(&o.buy_a)),
                ("buyCountA".into(), Tag::Int(o.buy_a.count as i32)),
                ("buyCountB".into(), Tag::Int(o.buy_b.as_ref().map_or(0, |b| b.count as i32))),
                ("demand".into(), Tag::Int(0)),
                ("maxUses".into(), Tag::Int(o.max_uses as i32)),
                ("netId".into(), Tag::Int(net_id)),
                ("priceMultiplierA".into(), Tag::Float(o.price_multiplier)),
                ("priceMultiplierB".into(), Tag::Float(0.0)),
                ("rewardExp".into(), Tag::Byte(o.reward_exp as i8)),
                ("sell".into(), self.trade_nbt(&o.sell)),
                ("tier".into(), Tag::Int(o.tier as i32)),
                ("traderExp".into(), Tag::Int(o.trader_exp as i32)),
                ("uses".into(), Tag::Int(o.uses as i32)),
            ];
            if let Some(b) = &o.buy_b {
                fields.push(("buyB".into(), self.trade_nbt(b)));
            }
            recipes.push(Tag::Compound(fields));
            if o.tier <= trades.tier {
                checks.push(TradeOffer {
                    net_id,
                    buy_a: o.buy_a.clone(),
                    buy_b: o.buy_b.clone(),
                    sell: o.sell.clone(),
                    left: o.max_uses.saturating_sub(o.uses),
                });
            }
        }
        let tiers: Vec<Tag> = TIER_EXP.iter().enumerate().map(|(i, e)| Tag::Compound(vec![(i.to_string(), Tag::Int(*e as i32))])).collect();
        let offers = Tag::Compound(vec![("Recipes".into(), Tag::List(10, recipes)), ("TierExpRequirements".into(), Tag::List(10, tiers))]);
        let mut w = ceres_codec::binary::W::new();
        w.uvarint(UPDATE_TRADE);
        w.u8(window);
        w.u8(WINDOW_TYPE_TRADING);
        w.varint(0); // slot count
        w.varint(trades.tier as i32);
        w.varlong(m.entity_id);
        w.varlong(player_eid);
        w.string(&self.trader_name(m));
        w.bool(true); // new trade screen
        w.bool(true); // economy trading
        nbt::write_root(&mut w, "", &offers, Flavor::Network);
        Some((w.0, checks))
    }

    fn trader_name(&self, m: &Mob) -> String {
        if let Some(n) = &m.name_tag {
            return n.clone();
        }
        let table = m
            .comps
            .get("minecraft:economy_trade_table")
            .or_else(|| m.comps.get("minecraft:trade_table"))
            .and_then(|t| t.get("table"))
            .and_then(|t| t.as_str())
            .unwrap_or("");
        let job = table.rsplit('/').next().unwrap_or("").trim_end_matches("_trades.json");
        match job {
            "armorer" => "Armeiro",
            "butcher" => "Açougueiro",
            "cartographer" => "Cartógrafo",
            "cleric" => "Clérigo",
            "farmer" => "Fazendeiro",
            "fisherman" => "Pescador",
            "fletcher" => "Flecheiro",
            "leather_worker" => "Coureiro",
            "librarian" => "Bibliotecário",
            "shepherd" => "Pastor",
            "stone_mason" => "Pedreiro",
            "tool_smith" => "Ferramenteiro",
            "weapon_smith" => "Armeiro de armas",
            "wandering_trader" => "Vendedor ambulante",
            _ => "Aldeão",
        }
        .to_string()
    }

    /// Right click on a mob that trades: opens its trade screen. False when it does not trade.
    pub(crate) fn open_trade(&mut self, sid: SessionId, m: &mut Mob) -> bool {
        let trades_here = m.comps.contains_key("minecraft:economy_trade_table") || m.comps.contains_key("minecraft:trade_table");
        if !trades_here || m.t.baby {
            return false;
        }
        if m.trades.is_none() {
            m.trades = self.roll_trades(m).map(Box::new);
        }
        let now = self.ticks;
        if let Some(t) = m.trades.as_mut() {
            if now.saturating_sub(t.restocked) >= RESTOCK_TICKS {
                for o in t.offers.iter_mut() {
                    o.uses = 0;
                }
                t.restocked = now;
            }
        }
        if m.trades.is_none() {
            return false;
        }
        self.close_container(sid, false);
        let Some(p) = self.players.get_mut(&sid) else { return true };
        p.window_counter = p.window_counter % 99 + 1;
        let (window, peid, world) = (p.window_counter, p.entity_id, p.world);
        let Some((pk, checks)) = self.trade_packet(m, window, peid) else { return false };
        let pos = [m.pos[0].floor() as i32, m.pos[1].floor() as i32, m.pos[2].floor() as i32];
        let Some(p) = self.players.get_mut(&sid) else { return true };
        p.out.push(pk);
        p.inventory.trade_offers = checks;
        p.inventory.trading = Some(m.entity_id);
        p.inventory.container = Some(inventory::OpenContainer { ui: TRADE_UI, window, world, pos, pair: None, items: Vec::new(), changed: false, menu: false });
        true
    }

    /// After a trade the player's request made: the offer is used, the villager learns, the player
    /// gets experience, and the screen shows the new state.
    pub(crate) fn finish_trade(&mut self, sid: SessionId) {
        let Some(p) = self.players.get_mut(&sid) else { return };
        let Some((net_id, times)) = p.inventory.trade_done.take() else { return };
        let Some(eid) = p.inventory.trading else { return };
        let (window, peid) = (p.inventory.container.as_ref().map_or(0, |c| c.window), p.entity_id);
        let i = (net_id - TRADE_NET_ID_BASE) as usize;
        let reward = self
            .with_mob(eid, |s, m| {
                let t = m.trades.as_mut()?;
                let o = t.offers.get_mut(i)?;
                o.uses = (o.uses + times).min(o.max_uses);
                t.exp += o.trader_exp * times;
                let reward = if o.reward_exp { (3 + rand::random::<u32>() % 4) * times } else { 0 };
                while (t.tier as usize) + 1 < TIER_EXP.len() && t.exp >= TIER_EXP[t.tier as usize + 1] {
                    t.tier += 1;
                }
                let at = m.pos;
                let (pk, checks) = s.trade_packet(m, window, peid)?;
                Some((reward, at, m.world, pk, checks))
            })
            .flatten();
        let Some((xp, at, world, pk, checks)) = reward else { return };
        if xp > 0 {
            self.spawn_xp(world, [at[0], at[1] + 0.5, at[2]], xp);
        }
        if let Some(p) = self.players.get_mut(&sid) {
            p.out.push(pk);
            p.inventory.trade_offers = checks;
        }
    }

    /// A trade screen is only valid while the trader is alive and near.
    pub(crate) fn trade_still_valid(&self, sid: SessionId) -> bool {
        let Some(p) = self.players.get(&sid) else { return false };
        let Some(eid) = p.inventory.trading else { return false };
        let feet = [p.pos[0], p.pos[1] - EYE_HEIGHT, p.pos[2]];
        self.mob_ref(eid).is_some_and(|m| m.alive() && m.world == p.world && filters::dist(m.pos, feet) < 10.0)
    }

    // ---------------------------------------------------------------- saving

    fn item_json(&self, it: &ItemDesc) -> Value {
        json!({"name": self.stack_name(it), "count": it.count, "meta": it.meta, "extra": STANDARD.encode(&it.extra)})
    }

    fn item_from_json(&self, v: &Value) -> Option<ItemDesc> {
        let mut it = self.simple_item(v["name"].as_str()?, v["count"].as_u64().unwrap_or(1).clamp(1, 64) as u16)?;
        it.meta = v["meta"].as_u64().unwrap_or(0) as u32;
        if let Some(extra) = v["extra"].as_str().and_then(|e| STANDARD.decode(e).ok()).filter(|e| !e.is_empty()) {
            it.extra = extra;
        }
        Some(it)
    }

    pub(crate) fn trades_json(&self, m: &Mob) -> Value {
        let Some(t) = &m.trades else { return Value::Null };
        let offers: Vec<Value> = t
            .offers
            .iter()
            .map(|o| {
                json!({
                    "a": self.item_json(&o.buy_a),
                    "b": o.buy_b.as_ref().map(|b| self.item_json(b)),
                    "sell": self.item_json(&o.sell),
                    "uses": o.uses,
                    "max_uses": o.max_uses,
                    "tier": o.tier,
                    "trader_exp": o.trader_exp,
                    "reward_exp": o.reward_exp,
                    "price_multiplier": o.price_multiplier,
                })
            })
            .collect();
        json!({"tier": t.tier, "exp": t.exp, "offers": offers})
    }

    pub(crate) fn trades_from_json(&self, v: &Value) -> Option<Trades> {
        let offers: Vec<Offer> = v["offers"]
            .as_array()?
            .iter()
            .filter_map(|o| {
                Some(Offer {
                    buy_a: self.item_from_json(&o["a"])?,
                    buy_b: if o["b"].is_null() { None } else { Some(self.item_from_json(&o["b"])?) },
                    sell: self.item_from_json(&o["sell"])?,
                    uses: o["uses"].as_u64().unwrap_or(0) as u32,
                    max_uses: o["max_uses"].as_u64().unwrap_or(12) as u32,
                    tier: o["tier"].as_u64().unwrap_or(0).min(4) as u8,
                    trader_exp: o["trader_exp"].as_u64().unwrap_or(1) as u32,
                    reward_exp: o["reward_exp"].as_bool().unwrap_or(true),
                    price_multiplier: o["price_multiplier"].as_f64().unwrap_or(0.0) as f32,
                })
            })
            .collect();
        (!offers.is_empty()).then(|| Trades {
            offers,
            tier: v["tier"].as_u64().unwrap_or(0).min(4) as u8,
            exp: v["exp"].as_u64().unwrap_or(0) as u32,
            restocked: self.ticks,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn potion_names() {
        assert_eq!(potion_id("nightvision"), Some(5));
        assert_eq!(potion_id("long_invisibility"), Some(8));
        assert_eq!(potion_id("strong_slowness"), Some(42));
        assert_eq!(potion_id("nope"), None);
    }

    #[test]
    fn mark_variant_filters() {
        let f = json!({"any_of": [{"test": "is_mark_variant", "value": 4}, {"test": "is_mark_variant", "value": 6}]});
        assert!(filter_ok(&f, 6));
        assert!(!filter_ok(&f, 0));
        assert!(filter_ok(&json!({"test": "is_mark_variant", "value": 0, "operator": "="}), 0));
    }
}
