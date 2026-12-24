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
    /// name over the head (None = the player's name)
    pub nametag: Option<String>,
    /// line under the name (health, rank...)
    pub score_tag: String,
    /// entity ids of players this one does not see
    pub hidden: HashSet<i64>,
    /// entity ids taken away from this one because they are far (sight.rs)
    pub far: HashSet<i64>,
    pub sight: Sight,
    /// came through one of the `proxies`
    pub proxied: bool,
    /// what the proxy measured to the player (ms)
    pub proxy_ping: Option<u32>,
    pub device: Device,
    /// chunks sent without their small plants
    pub bare: HashSet<(i32, i32)>,
    /// on the ground, as the server sees it
    pub on_ground: bool,
    /// movement in the last input (blocks per tick)
    pub velocity: [f32; 3],
    /// ticks of the last clicks (arm swings), for the clicks per second
    pub clicks: VecDeque<u64>,
    /// who hurt this player last, and when (tick)
    pub last_attacker: Option<(SessionId, u64)>,
    pub last_puppet_click: u64,
    /// fall damage is skipped until this tick (a plugin launched the player)
    pub no_fall_until: u64,
    /// the player's own skin, while a plugin has them wearing another
    pub own_skin: Option<std::rc::Rc<Vec<u8>>>,
    /// spinning with a riptide trident until this tick
    pub spin_until: u64,
    /// the player's inventory cannot be rearranged (menus, spectator items)
    pub lock_inventory: bool,
    /// nobody touches this player and they touch nobody: blocks go where they stand (and move
    /// them out), and hits, projectiles, items and mobs pass through. Walls still stop them.
    pub ghost: bool,
    /// whether the client was given the recipes (None: nothing yet)
    pub recipes: Option<bool>,
    /// block (and world) everyone sees this player cracking
    pub cracks: Option<([i32; 3], usize)>,
    /// block a plugin does not let this player mine, until they hit another
    pub no_mining: Option<[i32; 3]>,
    /// item and tick of the last use a plugin refused
    pub refused_use: Option<(i16, u64)>,
    /// the cameras the client was told about, with this height for the raised one
    pub camera_raised: Option<f32>,
    /// what the anti-cheat remembers
    pub guard: anticheat::Guard,
}

impl Default for PlayerExt {
    fn default() -> Self {
        PlayerExt {
            max_health: 20.0,
            walk_speed: 0.1,
            fly_speed: 0.05,
            may_fly: false,
            nametag: None,
            score_tag: String::new(),
            hidden: HashSet::new(),
            far: HashSet::new(),
            sight: Sight::default(),
            proxied: false,
            proxy_ping: None,
            device: Device::default(),
            bare: HashSet::new(),
            on_ground: true,
            velocity: [0.0; 3],
            clicks: VecDeque::new(),
            last_attacker: None,
            last_puppet_click: 0,
            no_fall_until: 0,
            own_skin: None,
            spin_until: 0,
            lock_inventory: false,
            ghost: false,
            recipes: None,
            cracks: None,
            no_mining: None,
            refused_use: None,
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

    pub(crate) fn feet(&self) -> [f32; 3] {
        [self.pos[0], self.pos[1] - 1.62, self.pos[2]]
    }

    /// Clicks in the last second.
    pub(crate) fn cps(&self, now: u64) -> u32 {
        self.ext.clicks.iter().filter(|t| now.saturating_sub(**t) < 20).count() as u32
    }
}

impl Server {
    /// `viewer` stops (or starts again) seeing `target`: body, name and tab list stay consistent.
    pub(crate) fn set_visible(&mut self, viewer: SessionId, target: SessionId, visible: bool) {
        if viewer == target {
            return;
        }
        let Some(t) = self.players.get(&target) else { return };
        let (eid, world) = (t.entity_id, t.world);
        let bundle = if visible { self.add_player_bundle(t) } else { None };
        let Some(v) = self.players.get_mut(&viewer) else { return };
        v.ext.far.remove(&eid);
        let changed = if visible { v.ext.hidden.remove(&eid) } else { v.ext.hidden.insert(eid) };
        if !changed || v.world != world || v.state != State::Spawned {
            return;
        }
        match bundle {
            Some(b) => v.out.extend(b),
            None => v.out.push(protocol::remove_actor(eid)),
        }
    }
}
