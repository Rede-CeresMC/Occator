//! Per-player state that plugins set (nametag, speeds, who they can see...) and measurements the
//! server keeps for them (clicks per second, speed, ping).

use super::*;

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
    /// the player's inventory cannot be rearranged (menus, spectator items)
    pub lock_inventory: bool,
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
            on_ground: true,
            velocity: [0.0; 3],
            clicks: VecDeque::new(),
            last_attacker: None,
            last_puppet_click: 0,
            no_fall_until: 0,
            lock_inventory: false,
            guard: anticheat::Guard::default(),
        }
    }
}

impl Player {
    pub(crate) fn can_fly(&self) -> bool {
        self.gamemode == 1 || self.gamemode == 6 || self.noclip || self.ext.may_fly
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
