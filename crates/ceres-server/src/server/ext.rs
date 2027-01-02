//! Per-player state that plugins set (nametag, speeds, who they can see...) and measurements the
//! server keeps for them (clicks per second, speed, ping).

use super::*;
use sight::{Device, Sight};

pub(crate) struct PlayerExt {
    pub max_health: f32,
    /// blocks per tick; vanilla 0.1 (Speed and Slowness multiply it)
    pub walk_speed: f32,
    pub fly_speed: f32,
    /// may fly outside creative
    pub may_fly: bool,
    /// has the permission `occator.shortcuts`: the chat with the shortcuts of an operator
    pub shortcuts: bool,
    /// name over the head (None = the player's name)
    pub nametag: Option<String>,
    /// line under the name (health, rank...)
    pub score_tag: String,
    /// `query.mark_variant` of the player in the packs
    pub mark_variant: i32,
    /// animation the player repeats, told to whoever starts seeing them
    pub looping: Option<String>,
    /// entity ids of players this one does not see
    pub hidden: HashSet<i64>,
    /// players whose body this one was given (audience.rs)
    pub near: FastSet<SessionId>,
    /// small things it was given (things.rs)
    pub things: FastSet<i64>,
    /// and those who were given this one's
    pub watchers: Vec<SessionId>,
    /// the last places the others were told
    pub trail: anticheat::Trail,
    /// packets of ours this client said it could not read
    pub complaints: u8,
    /// players in this one's player list
    pub listed: FastSet<SessionId>,
    /// this one's entry in the list, by protocol
    pub list_entry: Vec<(u32, protocol::SharedBatch)>,
    /// moved since the others were told; the value: on the ground
    pub step: Option<bool>,
    /// entity ids of mobs and puppets taken away from this one because they are far (sight.rs)
    pub far: HashSet<i64>,
    pub sight: Sight,
    /// the login proved to be of the account it says
    pub verified: bool,
    /// came through one of the `proxies`
    pub proxied: bool,
    /// what the proxy measured to the player (ms)
    pub proxy_ping: Option<u32>,
    pub device: Device,
    /// chunks sent without their small plants
    pub bare: FastSet<(i32, i32)>,
    /// the feet rest on a block ([`footing`])
    pub on_ground: bool,
    /// their game says when something stops them
    pub tells_ground: bool,
    /// times they came down on a block
    pub landings: u32,
    /// the last landing, until the tick has seen it: the block and the height of the feet
    pub landed: Option<([i32; 3], f32)>,
    /// the tick they last walked, turned the camera, jumped or used something; 0: not yet known
    pub active_at: u64,
    /// until this tick the camera may turn because of a teleport
    pub turned_until: u64,
    /// movement in the last input (blocks per tick)
    pub velocity: [f32; 3],
    /// ticks of the last clicks (arm swings), for the clicks per second
    pub clicks: VecDeque<u64>,
    /// who hurt this player last, and when (tick)
    pub last_attacker: Option<(SessionId, u64)>,
    /// what the last hit took before armor and enchantments (`classic_combat`)
    pub last_hit: f32,
    /// a hit of a plugin would have killed, and it asked to be told instead
    pub spared: bool,
    /// tick from which the rod of this player can hit again
    pub rod_ready: u64,
    pub last_puppet_click: u64,
    /// the double chest waiting for the next menu (menus.rs)
    pub ready_chest: Option<menus::ReadyChest>,
    /// blocks only they see, and the ones that come next (preview.rs)
    pub preview: Option<preview::Preview>,
    pub preview_next: Option<preview::Model>,
    /// chunks in the queue are only to show it somewhere else: they go faster
    pub preview_moved: bool,
    /// opens menus of 54 slots, or is about to: a chest is kept waiting
    pub opens_double: bool,
    /// tick the window the server closed is gone from the screen
    pub window_gone: u64,
    /// input of the player in which the mining started
    pub mining_since: u32,
    /// when it connected
    pub since: Instant,
    /// what the player's file has (a hash), not to write the same again
    pub saved: std::cell::Cell<Option<u64>>,
    /// tick of the last hit that did not count and was told in the log
    pub refused_hit: Option<u64>,
    /// fall damage is skipped until this tick (a plugin launched the player)
    pub no_fall_until: u64,
    /// thrown up by the wind from this height, and when: the fall is forgiven down to there
    pub soft_fall: Option<(f32, u64)>,
    /// the last blocks they put (clicks.rs)
    pub puts: VecDeque<clicks::Put>,
    /// the player's own skin, while a plugin has them wearing another
    pub own_skin: Option<std::rc::Rc<Vec<u8>>>,
    /// spinning with a riptide trident until this tick
    pub spin_until: u64,
    /// the player's inventory cannot be rearranged (menus, spectator items)
    pub lock_inventory: bool,
    /// nobody touches this player and they touch nobody: blocks go where they stand (and move
    /// them out), and hits, projectiles, items and mobs pass through. Walls still stop them.
    pub ghost: bool,
    /// staff nobody should know of: who comes in does not see them, and those they are hidden from
    /// do not have them in the player list nor in /list
    pub vanished: bool,
    /// others do not see what is in the hands nor the armor (never seen on an invisible player)
    pub hide_items: bool,
    /// controls taken away (bits of `protocol::input_locks`)
    pub locks: u32,
    /// the boss bar on the player's screen
    pub bossbar: Option<BossBar>,
    /// whether the client was given the recipes (None: nothing yet)
    pub recipes: Option<bool>,
    /// block (and world) everyone sees this player cracking
    pub cracks: Option<([i32; 3], usize)>,
    /// block a plugin does not let this player mine, until they hit another
    pub no_mining: Option<[i32; 3]>,
    /// item and tick of the last use a plugin refused
    pub refused_use: Option<(i16, u64)>,
    /// attribute packets still to send so that the link images of a form show up
    pub form_images: u8,
    /// the cameras the client was told about, with this height for the raised one
    pub camera_raised: Option<f32>,
    /// what the anti-cheat remembers
    pub guard: anticheat::Guard,
}

#[derive(Clone, PartialEq)]
pub(crate) struct BossBar {
    pub title: String,
    pub progress: f32,
    pub color: u8,
}

/// The packets that turn the bar on the screen into the wanted one. The game ignores a second "show"
/// while the bar is up: the title and the progress have events of their own.
fn bossbar_packets(eid: i64, old: Option<&BossBar>, new: Option<&BossBar>) -> Vec<Vec<u8>> {
    let Some(b) = new else { return vec![protocol::boss_event(eid, 2, "", 0.0, 0)] };
    let send = |event| protocol::boss_event(eid, event, &b.title, b.progress, b.color);
    match old {
        Some(o) if o.color == b.color => {
            let mut out = Vec::new();
            if o.title != b.title {
                out.push(send(5));
            }
            if o.progress != b.progress {
                out.push(send(4));
            }
            out
        }
        // new, or another color: made again
        _ => vec![protocol::boss_event(eid, 2, "", 0.0, 0), send(0)],
    }
}

impl Player {
    pub(crate) fn show_bossbar(&mut self, bar: Option<BossBar>) {
        self.out.extend(bossbar_packets(self.entity_id, self.ext.bossbar.as_ref(), bar.as_ref()));
        self.ext.bossbar = bar;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bossbar_updates_without_showing_again() {
        let bar = |title: &str, progress, color| BossBar { title: title.into(), progress, color };
        // the event comes right after the packet id and the entity id (one byte each)
        let events = |o: Option<&BossBar>, n: Option<&BossBar>| bossbar_packets(1, o, n).iter().map(|p| p[2]).collect::<Vec<_>>();
        let a = bar("01:39", 0.5, 3);
        assert_eq!(events(None, Some(&a)), [2, 0]);
        assert_eq!(events(Some(&a), Some(&a)), [0u8; 0]);
        assert_eq!(events(Some(&a), Some(&bar("01:38", 0.4, 3))), [5, 4]);
        assert_eq!(events(Some(&a), Some(&bar("01:39", 0.5, 2))), [2, 0]);
        assert_eq!(events(Some(&a), None), [2]);
    }
}

impl Default for PlayerExt {
    fn default() -> Self {
        PlayerExt {
            max_health: 20.0,
            walk_speed: 0.1,
            fly_speed: 0.05,
            may_fly: false,
            shortcuts: false,
            nametag: None,
            score_tag: String::new(),
            mark_variant: 0,
            looping: None,
            hidden: HashSet::new(),
            near: Default::default(),
            things: Default::default(),
            watchers: Vec::new(),
            trail: Default::default(),
            complaints: 0,
            listed: Default::default(),
            list_entry: Vec::new(),
            step: None,
            far: HashSet::new(),
            sight: Sight::default(),
            verified: false,
            proxied: false,
            proxy_ping: None,
            device: Device::default(),
            bare: FastSet::default(),
            on_ground: true,
            tells_ground: false,
            landings: 0,
            active_at: 0,
            turned_until: 0,
            landed: None,
            velocity: [0.0; 3],
            clicks: VecDeque::new(),
            last_attacker: None,
            last_hit: 0.0,
            spared: false,
            rod_ready: 0,
            last_puppet_click: 0,
            ready_chest: None,
            preview: None,
            preview_next: None,
            preview_moved: false,
            opens_double: false,
            window_gone: 0,
            mining_since: 0,
            since: Instant::now(),
            saved: Default::default(),
            refused_hit: None,
            no_fall_until: 0,
            soft_fall: None,
            puts: VecDeque::new(),
            own_skin: None,
            spin_until: 0,
            lock_inventory: false,
            ghost: false,
            vanished: false,
            hide_items: false,
            locks: 0,
            bossbar: None,
            recipes: None,
            cracks: None,
            no_mining: None,
            refused_use: None,
            form_images: 0,
            camera_raised: None,
            guard: anticheat::Guard::default(),
        }
    }
}

impl Player {
    pub(crate) fn can_fly(&self) -> bool {
        self.gamemode == 1 || self.gamemode == 6 || self.noclip || self.ext.may_fly
    }

    /// Nothing in the world can touch this player.
    pub(crate) fn bodiless(&self) -> bool {
        self.gamemode == 6 || self.ext.ghost
    }

    /// Others see neither the armor nor what is in the hands. (The Invisibility effect hides the
    /// hands only: the armor gives the player away, as in the game.)
    pub(crate) fn bare(&self) -> bool {
        self.ext.hide_items || self.actor_state.invisible || self.gamemode == 6
    }

    pub(crate) fn empty_handed(&self) -> bool {
        self.bare() || self.actor_state.unseen
    }

    /// What others see in the hand.
    pub(crate) fn shown_item(&self) -> &protocol::ItemDesc {
        static NOTHING: std::sync::LazyLock<protocol::ItemDesc> = std::sync::LazyLock::new(Default::default);
        if self.empty_handed() { &NOTHING } else { self.inventory.held_item() }
    }

    pub(crate) fn feet(&self) -> [f32; 3] {
        [self.pos[0], self.pos[1] - 1.62, self.pos[2]]
    }

    /// Milliseconds there and back, once measured.
    pub(crate) fn ping(&self) -> Option<u32> {
        self.ext.proxy_ping.or(self.ext.guard.ping.map(|v| v.round() as u32))
    }

    pub(crate) fn count_click(&mut self, now: u64) {
        while self.ext.clicks.front().is_some_and(|t| now.saturating_sub(*t) >= 20) {
            self.ext.clicks.pop_front();
        }
        if self.ext.clicks.back() != Some(&now) {
            self.ext.clicks.push_back(now);
        }
    }

    /// Clicks in the last second.
    pub(crate) fn cps(&self, now: u64) -> u32 {
        self.ext.clicks.iter().filter(|t| now.saturating_sub(**t) < 20).count() as u32
    }
}
