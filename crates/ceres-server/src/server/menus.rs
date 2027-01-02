//! Chest menus for plugins, with no chest anywhere: the window is the inventory of an invisible
//! entity (no model, no collision, no nametag) that only that player knows about and that follows
//! the player every tick, so the menu never closes for distance (flying, elytra, teleports) and
//! nothing appears in the world. It has 27 slots (the client keeps the chest minecart's size: no
//! entity tried showed 54).
//! With 54 slots the client needs a double chest: only that player is sent one, under the floor
//! where nobody looks, or behind them when the floor is thin. The client takes some ticks to have it
//! ready, so who is about to open one (beside a clickable entity, or who opened one before) has it
//! under the floor already, and the window opens with the click ([`ReadyChest`]).
//! Nobody can take the items: each click is refused and reported to the plugin. Except in the slots
//! the plugin left free, where the player puts and takes items as in a chest (`free`): what they
//! hold is told to the plugin after each change and when the menu closes.

use super::*;
use crate::server::inventory::OpenContainer;
use ceres_codec::nbt::Tag;
use ceres_protocol::ItemDesc;
use serde_json::json;

const EYE_HEIGHT: f32 = 1.62;

#[derive(Clone)]
pub(crate) struct FakeMenu {
    pub plugin: String,
    pub id: String,
    pub title: String,
    pub items: Vec<ItemDesc>,
    /// slots that are the player's to use
    pub free: Vec<bool>,
    pub window: u8,
    /// the invisible entity holding the menu, and where the player last saw it
    pub entity: i64,
    pub entity_pos: [f32; 3],
    /// tick the window opens (the client must have the entity first)
    pub open_at: Option<u64>,
    pub window_type: u8,
    /// 54 slots: the double chest only this player sees (world, halves), instead of the entity
    pub chest: Option<(usize, [[i32; 3]; 2])>,
    /// tick everything is sent again, after clicks were refused
    pub resend_at: Option<u64>,
}

/// A double chest only this player has, out of sight, for the next menu to open without waiting.
pub(crate) struct ReadyChest {
    world: usize,
    halves: [[i32; 3]; 2],
    /// what is there for everyone else: if it changes, the client was told and has no chest
    real: [i32; 2],
    title: String,
    /// tick from which the client can open it
    from: u64,
}

impl ReadyChest {
    /// Whether the chest is in this chunk.
    pub(crate) fn in_chunk(&self, x: i32, z: i32) -> bool {
        self.halves.iter().any(|h| (h[0] >> 4, h[2] >> 4) == (x, z))
    }
}

/// Ticks the client takes to have the double chest ready to open.
const CHEST_DELAY: u64 = 3;
/// Further than this from its chest the client closes the window.
const CHEST_REACH: f32 = 6.0;
/// A chest that waits for a menu is moved when the player is this far from it.
const READY_REACH: f32 = 4.0;
/// Every so many ticks each player's waiting chest is looked at.
const READY_EVERY: u64 = 5;
/// Who is this near to an entity of a plugin may be about to click it.
const NEAR_ENTITY: f32 = 9.0;
/// Clicks come many times a second: what they refuse is sent whole again only this often (ticks).
const RESEND_EVERY: u64 = 4;
/// Ticks a window the server closed takes to be gone.
const CLOSING: u64 = 3;

impl Player {
    /// Opens the window of the menu, if the client is ready for it.
    fn show_menu(&mut self, tick: u64) {
        let block = [self.pos[0], self.pos[1] - EYE_HEIGHT, self.pos[2]].map(|c| c.floor() as i32);
        let Some(m) = self.menu.as_mut().filter(|m| m.open_at.is_some_and(|t| t <= tick)) else { return };
        m.open_at = None;
        self.out.push(match m.chest {
            Some((_, halves)) => protocol::open_block_container(m.window, m.window_type, halves[0]),
            None => protocol::open_entity_container(m.window, m.window_type, block, m.entity),
        });
        self.out.push(protocol::inventory_content(m.window as u32, &m.items));
    }
}

impl Server {
    fn feet_of(&self, sid: SessionId) -> Option<[f32; 3]> {
        let p = self.players.get(&sid)?;
        Some([p.pos[0], p.pos[1] - EYE_HEIGHT, p.pos[2]])
    }

    /// Opens a plugin menu for the player (closing what they had open).
    pub(crate) fn open_menu(&mut self, sid: SessionId, plugin: &str, id: &str, title: &str, items: Vec<ItemDesc>, free: Vec<bool>) {
        self.close_container(sid, true);
        let title: String = title.chars().take(64).collect();
        let Some(p) = self.players.get_mut(&sid) else { return };
        let mut items = items;
        for it in items.iter_mut().filter(|it| !it.is_empty()) {
            it.stack_id = p.inventory.alloc_id();
        }
        // another page of what is on the screen: the same window, with other items
        let same = |m: &&mut FakeMenu| m.open_at.is_none() && m.title == title && m.items.len() == items.len() && !m.free.contains(&true) && !free.contains(&true);
        if let Some(m) = p.menu.as_mut().filter(|_| !p.dead).filter(same) {
            let old = m.clone();
            (m.plugin, m.id, m.items) = (plugin.to_string(), id.to_string(), items);
            p.out.push(protocol::inventory_content(m.window as u32, &m.items));
            let name = p.name.clone();
            if (old.plugin.as_str(), old.id.as_str()) != (plugin, id) {
                self.menu_closed_event(&name, &old);
            }
            return;
        }
        if p.menu.is_some() {
            self.close_menu(sid, true, true);
        }
        let Some(p) = self.players.get_mut(&sid) else { return };
        if p.dead || p.state != State::Spawned {
            return;
        }
        let entity = self.next_entity_id;
        self.next_entity_id += 1;
        let feet = self.feet_of(sid).unwrap_or_default();
        let double = items.len() > 27;
        let (chest, ready) = if double { self.chest_to_open(sid, feet, &title) } else { (None, self.ticks + 1) };
        let Some(p) = self.players.get_mut(&sid) else { return };
        p.ext.opens_double |= double;
        p.window_counter = p.window_counter % 99 + 1;
        if chest.is_none() {
            p.out.push(protocol::add_menu_entity(entity, "minecraft:chest_minecart", feet, &title, items.len() as i32));
        }
        p.menu = Some(FakeMenu {
            plugin: plugin.to_string(),
            id: id.to_string(),
            title,
            items,
            free,
            window: p.window_counter,
            entity,
            entity_pos: feet,
            open_at: Some(ready.max(p.ext.window_gone)),
            window_type: protocol::WINDOW_TYPE_CONTAINER,
            chest,
            resend_at: None,
        });
        p.show_menu(self.ticks);
    }

    /// The double chest a menu opens, and the tick it can: the one that was waiting, if it is still
    /// good, or a new one.
    fn chest_to_open(&mut self, sid: SessionId, feet: [f32; 3], title: &str) -> (Option<(usize, [[i32; 3]; 2])>, u64) {
        if let Some(r) = self.players.get_mut(&sid).and_then(|p| p.ext.ready_chest.take()) {
            if self.still_ready(sid, &r, feet, CHEST_REACH - 1.0) {
                if r.title != title {
                    self.show_chest(sid, r.halves, title, false);
                }
                return (Some((r.world, r.halves)), r.from);
            }
            self.take_chest_away(sid, Some((r.world, r.halves)));
        }
        let (world, halves) = self.place_for_chest(sid, feet);
        self.show_chest(sid, halves, title, true);
        (Some((world, halves)), self.ticks + CHEST_DELAY)
    }

    /// Sends the double chest to its player (`blocks` false: only the title changed).
    fn show_chest(&mut self, sid: SessionId, halves: [[i32; 3]; 2], title: &str, blocks: bool) {
        let chest = self.gd.default_block("minecraft:chest").unwrap_or_default();
        let Some(p) = self.players.get_mut(&sid) else { return };
        for (at, other) in [(halves[0], halves[1]), (halves[1], halves[0])] {
            let tile = Tag::Compound(vec![
                ("id".into(), Tag::String("Chest".into())),
                ("CustomName".into(), Tag::String(title.to_string())),
                ("pairx".into(), Tag::Int(other[0])),
                ("pairz".into(), Tag::Int(other[2])),
            ]);
            if blocks {
                p.out.push(protocol::update_block(at, chest));
            }
            p.out.push(protocol::block_actor_data(at, &tile));
        }
    }

    fn blocks_at(&mut self, world: usize, halves: [[i32; 3]; 2]) -> [i32; 2] {
        halves.map(|at| self.worlds.worlds[world].get_block(at, &self.gd))
    }

    /// Whether blocks nobody sees through cover both places: on top and all around (from below it
    /// would take flying under the floor).
    fn buried(&mut self, world: usize, halves: [[i32; 3]; 2]) -> bool {
        let (gd, w) = (&self.gd, &mut self.worlds.worlds[world]);
        let mut solid = |x: i32, y: i32, z: i32| gd.hides_what_is_behind(w.get_block([x, y, z], gd));
        let [[x, y, z], _] = halves;
        solid(x, y, z)
            && solid(x + 1, y, z)
            && [(0, 1, 0), (1, 1, 0), (-1, 0, 0), (2, 0, 0), (0, 0, 1), (1, 0, 1), (0, 0, -1), (1, 0, -1)]
                .into_iter()
                .all(|(a, b, c)| solid(x + a, y + b, z + c))
            && halves.iter().all(|h| w.get_block_entity(*h, gd).is_none())
    }

    fn still_ready(&mut self, sid: SessionId, r: &ReadyChest, feet: [f32; 3], reach: f32) -> bool {
        self.players.get(&sid).is_some_and(|p| p.world == r.world)
            && (0..3).all(|k| (r.halves[0][k] as f32 + 0.5 - feet[k]).abs() <= reach)
            && self.blocks_at(r.world, r.halves) == r.real
            && self.buried(r.world, r.halves)
    }

    /// Keeps a double chest waiting out of sight of who may open a menu soon.
    fn keep_chest_ready(&mut self, sid: SessionId) {
        let Some(p) = self.players.get(&sid) else { return };
        if p.menu.is_some() || p.dead || p.state != State::Spawned {
            return;
        }
        let (world, feet) = (p.world, self.feet_of(sid).unwrap_or_default());
        let near = |q: &puppets::Puppet| {
            q.world == world && !matches!(q.look, puppets::Look::Text) && (0..3).all(|k| (q.pos[k] - feet[k]).abs() < NEAR_ENTITY) && q.seen_by(p)
        };
        let wanted = p.ext.opens_double || self.puppets.iter().any(near);
        if let Some(r) = self.players.get_mut(&sid).and_then(|p| p.ext.ready_chest.take()) {
            if self.still_ready(sid, &r, feet, READY_REACH) {
                self.players.get_mut(&sid).unwrap().ext.ready_chest = Some(r);
                return;
            }
            self.take_chest_away(sid, Some((r.world, r.halves)));
        }
        if !wanted {
            return;
        }
        let [x, y, z] = feet.map(|c| c.floor() as i32);
        for depth in [2, 3, 4] {
            for (dx, dz) in [(0, 0), (-1, 0), (0, 1), (0, -1), (-1, 1), (-1, -1), (1, 0), (-2, 0), (0, 2), (0, -2), (-1, 2), (-1, -2)] {
                let at = [x + dx, y - depth, z + dz];
                let halves = [at, [at[0] + 1, at[1], at[2]]];
                if self.buried(world, halves) {
                    let real = self.blocks_at(world, halves);
                    self.show_chest(sid, halves, "", true);
                    let from = self.ticks + CHEST_DELAY;
                    self.players.get_mut(&sid).unwrap().ext.ready_chest = Some(ReadyChest { world, halves, real, title: String::new(), from });
                    return;
                }
            }
        }
    }

    /// Where the client is shown the double chest of a menu.
    fn place_for_chest(&mut self, sid: SessionId, feet: [f32; 3]) -> (usize, [[i32; 3]; 2]) {
        let p = &self.players[&sid];
        let (world, look) = (p.world, projectiles::look_vector(p.rot[0], p.rot[1]));
        let [x, y, z] = feet.map(|c| c.floor() as i32);
        let pair = |a: [i32; 3]| [a, [a[0] + 1, a[1], a[2]]];
        let gd = &self.gd;
        let w = &mut self.worlds.worlds[world];
        for depth in [2, 3] {
            for (dx, dz) in [(0, 0), (-1, 0), (0, 1), (0, -1), (-1, 1), (-1, -1)] {
                let halves = pair([x + dx, y - depth, z + dz]);
                let hidden = halves.iter().all(|h| {
                    gd.hides_what_is_behind(w.get_block(*h, gd))
                        && gd.hides_what_is_behind(w.get_block([h[0], h[1] + 1, h[2]], gd))
                        && w.get_block_entity(*h, gd).is_none()
                });
                if hidden {
                    return (world, halves);
                }
            }
        }
        let behind = [feet[0] - look[0] * 1.6, feet[1] - look[1] * 2.8, feet[2] - look[2] * 1.6].map(|c| c.floor() as i32);
        let free = [0, 1, 2, -1].map(|up| pair([behind[0], behind[1] + up, behind[2]]));
        let halves = free.into_iter().find(|h| h.iter().all(|at| w.get_block_entity(*at, gd).is_none()));
        (world, halves.unwrap_or(free[0]))
    }

    /// The player sees again what is really where the chest of the menu was.
    fn take_chest_away(&mut self, sid: SessionId, chest: Option<(usize, [[i32; 3]; 2])>) {
        let Some((world, halves)) = chest else { return };
        if self.players.get(&sid).is_none_or(|p| p.world != world) {
            return;
        }
        for at in halves {
            let w = &mut self.worlds.worlds[world];
            let real = protocol::update_block(at, w.get_block(at, &self.gd));
            let tile = w.get_block_entity(at, &self.gd).map(|t| protocol::block_actor_data(at, &t));
            if let Some(p) = self.players.get_mut(&sid) {
                p.out.push(real);
                p.out.extend(tile);
            }
        }
    }

    /// Changes one slot of the open menu of this plugin.
    pub(crate) fn set_menu_item(&mut self, sid: SessionId, plugin: &str, slot: usize, mut item: ItemDesc) {
        let Some(p) = self.players.get_mut(&sid) else { return };
        let Some(m) = p.menu.as_mut().filter(|m| m.plugin == plugin) else { return };
        if slot >= m.items.len() {
            return;
        }
        if !item.is_empty() {
            item.stack_id = p.inventory.alloc_id();
        }
        m.items[slot] = item;
        if m.open_at.is_none() {
            p.out.push(protocol::inventory_slot(m.window as u32, slot as u32, &m.items[slot]));
        }
    }

    /// Closes the menu. `by_server`: the client's window must be closed too. `notify`: tell the
    /// plugin (on_menu_close).
    pub(crate) fn close_menu(&mut self, sid: SessionId, by_server: bool, notify: bool) {
        let Some(p) = self.players.get_mut(&sid) else { return };
        let Some(m) = p.menu.take() else { return };
        if by_server && m.open_at.is_none() {
            p.ext.window_gone = self.ticks + CLOSING;
            p.out.push(protocol::container_close(m.window, m.window_type, true));
        }
        p.ext.last_puppet_click = 0; // the next click on the entity opens it again
        let (name, world_now) = (p.name.clone(), p.world);
        if m.chest.is_none() {
            p.out.push(protocol::remove_actor(m.entity));
        }
        match m.chest {
            // it stays there for the next one
            Some((world, halves)) if world_now == world && self.buried(world, halves) => {
                let (real, from) = (self.blocks_at(world, halves), m.open_at.unwrap_or(self.ticks));
                let ready = ReadyChest { world, halves, real, title: m.title.clone(), from };
                self.players.get_mut(&sid).unwrap().ext.ready_chest = Some(ready);
            }
            _ => self.take_chest_away(sid, m.chest),
        }
        // the player's own inventory may have been touched by refused clicks
        self.sync_full_inventory(sid);
        if notify {
            self.menu_closed_event(&name, &m);
        }
    }

    pub(crate) fn menu_closed_event(&mut self, player: &str, m: &FakeMenu) {
        let Some(idx) = self.plugins.index_of(&m.plugin) else { return };
        self.menu_items_event(idx, player, m, true);
        self.plugin_event(idx, json!({"event": "menu_close", "player": player, "menu": m.id}));
    }

    /// What is in the slots the player may use (null in the others).
    fn menu_items_event(&mut self, idx: usize, player: &str, m: &FakeMenu, closed: bool) {
        if m.free.contains(&true) {
            let view = |(it, free): (&ItemDesc, &bool)| if *free { self.item_view(it) } else { serde_json::Value::Null };
            let items: Vec<_> = m.items.iter().zip(&m.free).map(view).collect();
            self.plugin_event(idx, json!({"event": "menu_items", "player": player, "menu": m.id, "items": items, "closed": closed}));
        }
    }

    /// The slots of the menu named in a request.
    fn menu_slots(req: &protocol::StackRequest) -> Vec<protocol::SlotRef> {
        use protocol::container as c;
        // the menu's slots are whatever is not the player's own inventory
        let own = [c::ARMOR, c::COMBINED_HOTBAR_AND_INVENTORY, c::HOTBAR, c::INVENTORY, c::CRAFTING_INPUT, c::OFFHAND, c::CURSOR, c::CREATED_OUTPUT];
        let mut slots = Vec::new();
        for a in &req.actions {
            match a {
                protocol::StackAction::Move { src, dst, .. } => slots.extend([src.clone(), dst.clone()]),
                protocol::StackAction::Swap { a, b } => slots.extend([a.clone(), b.clone()]),
                protocol::StackAction::Drop { src, .. } | protocol::StackAction::Remove { src, .. } => slots.push(src.clone()),
                _ => {}
            }
        }
        slots.retain(|s| !own.contains(&s.container));
        slots
    }

    /// A request about the menu's free slots only: the menu becomes the open container of the
    /// inventory until [`Server::return_menu`]. False when it is not that kind of request.
    pub(crate) fn lend_menu(&mut self, sid: SessionId, req: &protocol::StackRequest) -> bool {
        let Some(p) = self.players.get_mut(&sid) else { return false };
        let Some(m) = p.menu.as_ref().filter(|m| m.open_at.is_none()) else { return false };
        let slots = Self::menu_slots(req);
        let Some(ui) = slots.first().map(|s| s.container) else { return false };
        if p.dead || !slots.iter().all(|s| s.container == ui && m.free.get(s.slot as usize) == Some(&true)) {
            return false;
        }
        p.inventory.container = Some(OpenContainer {
            ui,
            window: m.window,
            world: p.world,
            pos: [0; 3],
            pair: None,
            items: m.items.clone(),
            changed: false,
            menu: true,
        });
        true
    }

    /// Whether the lent menu is still the open one (a plugin asked about the move may have closed
    /// it), with the items it has now.
    pub(crate) fn refresh_lent_menu(&mut self, sid: SessionId) -> bool {
        let Some(p) = self.players.get_mut(&sid) else { return false };
        match (p.menu.as_ref(), p.inventory.container.as_mut()) {
            (Some(m), Some(c)) if c.menu && c.window == m.window => {
                c.items = m.items.clone();
                true
            }
            _ => false,
        }
    }

    /// Ends [`Server::lend_menu`]: what changed goes to the menu, and the plugin hears of it.
    pub(crate) fn return_menu(&mut self, sid: SessionId, done: bool) {
        let Some(p) = self.players.get_mut(&sid) else { return };
        let Some(c) = p.inventory.container.take_if(|c| c.menu) else { return };
        let Some(m) = p.menu.as_mut().filter(|m| m.window == c.window) else { return };
        if !done {
            p.out.push(protocol::inventory_content(m.window as u32, &m.items));
            return;
        }
        if !c.changed {
            return;
        }
        m.items = c.items;
        let (name, m) = (p.name.clone(), m.clone());
        if let Some(idx) = self.plugins.index_of(&m.plugin) {
            self.menu_items_event(idx, &name, &m, false);
        }
    }

    /// Opens the windows the client is ready for, and keeps each menu entity on its player.
    pub(crate) fn tick_menus(&mut self) {
        let tick = self.ticks;
        let mut stale = Vec::new();
        for (sid, p) in self.players.iter_mut() {
            let feet = [p.pos[0], p.pos[1] - EYE_HEIGHT, p.pos[2]];
            let Some(m) = p.menu.as_mut() else { continue };
            if m.chest.is_none() && m.entity_pos != feet {
                m.entity_pos = feet;
                p.out.push(protocol::move_actor_absolute(m.entity, feet, false, true));
            }
            if m.resend_at.is_some_and(|t| t <= tick) {
                m.resend_at = None;
                p.out.push(protocol::inventory_content(m.window as u32, &m.items));
                stale.push(*sid);
            }
            p.show_menu(tick);
        }
        for sid in stale {
            self.sync_full_inventory(sid);
        }
        let turn = tick % READY_EVERY;
        let sids: Vec<_> = self.players.iter().filter(|(sid, _)| **sid as u64 % READY_EVERY == turn).map(|(sid, _)| *sid).collect();
        for sid in sids {
            self.keep_chest_ready(sid);
        }
    }

    /// The client closed a window: true if it was the menu.
    pub(crate) fn on_menu_window_closed(&mut self, sid: SessionId, window: u8) -> bool {
        let is_menu = self.players.get(&sid).and_then(|p| p.menu.as_ref()).is_some_and(|m| m.window == window && m.open_at.is_none());
        if is_menu {
            self.close_menu(sid, false, true);
        }
        is_menu
    }

    /// An item stack request while a menu is open: anything touching the menu is refused and
    /// becomes a click for the plugin. Returns true when the request was handled here.
    pub(crate) fn menu_stack_request(&mut self, sid: SessionId, req: &protocol::StackRequest) -> bool {
        let Some(p) = self.players.get(&sid) else { return false };
        let Some(m) = p.menu.as_ref() else { return false };
        let slots = Self::menu_slots(req);
        // of a move between a free slot and a button, the button was clicked
        let button = slots.iter().find(|s| m.free.get(s.slot as usize) != Some(&true));
        let Some(slot) = button.or(slots.first()).map(|s| s.slot) else { return false };
        crate::logfile::log(&format!("[Menus] {} clicked slot {slot} of {} ({:?})", p.name, m.id, req.actions));
        let (plugin, id, name) = (m.plugin.clone(), m.id.clone(), p.name.clone());
        let tick = self.ticks;
        let p = self.players.get_mut(&sid).unwrap();
        p.out.push(protocol::item_stack_response(req.id, false, &[]));
        let Some(m) = p.menu.as_mut() else { return true };
        let item = m.items.get(slot as usize);
        if let Some(item) = item {
            p.out.push(protocol::inventory_slot(m.window as u32, slot as u32, item));
        }
        let known = item.is_some();
        m.resend_at.get_or_insert(tick + RESEND_EVERY);
        if known {
            if let Some(idx) = self.plugins.index_of(&plugin) {
                self.plugin_event(idx, json!({"event": "menu_click", "player": name, "menu": id, "slot": slot}));
            }
        }
        true
    }

    /// After a teleport: the menu entity jumps along with the player (the window stays open). A
    /// double chest cannot: the menu closes when it is left behind.
    pub(crate) fn follow_menu(&mut self, sid: SessionId) {
        let Some(feet) = self.feet_of(sid) else { return };
        let Some(p) = self.players.get_mut(&sid) else { return };
        let Some(m) = p.menu.as_mut() else { return };
        if let Some((_, halves)) = m.chest {
            if (0..3).any(|k| (halves[0][k] as f32 + 0.5 - feet[k]).abs() > CHEST_REACH) {
                self.close_menu(sid, true, true);
            }
            return;
        }
        m.entity_pos = feet;
        p.out.push(protocol::move_actor_absolute(m.entity, feet, false, true));
    }
}
