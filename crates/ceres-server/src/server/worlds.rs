//! Worlds as plugins use them: loaded and unloaded while the server runs, copied from a template,
//! and put back as they were after a match.

use super::*;

/// Left in the folders plugins make, the only ones a plugin may delete.
const MADE_BY_PLUGIN: &str = ".occator-temp";

impl Server {
    /// Removes everything that lives in a world but its players.
    pub(crate) fn clear_entities(&mut self, world: usize) {
        let mut gone: Vec<i64> = Vec::new();
        gone.extend(self.items.iter().filter(|e| e.world == world).map(|e| e.entity_id));
        gone.extend(self.mobs.iter().filter(|e| e.world == world).map(|e| e.entity_id));
        gone.extend(self.xp_orbs.iter().filter(|e| e.world == world).map(|e| e.entity_id));
        gone.extend(self.projectiles.iter().filter(|e| e.world == world).map(|e| e.eid()));
        gone.extend(self.mob_projectiles.iter().filter(|e| e.world == world).map(|e| e.entity_id));
        for eid in gone {
            self.broadcast(&protocol::remove_actor(eid), |_, q| q.world == world);
        }
        self.items.retain(|e| e.world != world);
        for m in self.mobs.iter_mut().filter(|m| m.world == world) {
            m.gone = true; // the mob tick takes it out and fixes its index
        }
        self.xp_orbs.retain(|e| e.world != world);
        self.projectiles.retain(|e| e.world != world);
        self.mob_projectiles.retain(|e| e.world != world);
        self.fireworks.retain(|e| e.world != world);
        self.bobbers.retain(|e| e.world != world);
        self.bolts.retain(|e| e.world != world);
        self.falling.retain(|e| e.world != world);
    }

    /// Forgets what the server was about to do in a world (liquids, redstone, furnaces...).
    fn forget_world_work(&mut self, world: usize) {
        self.liquid_queue.retain(|k, _| k.0 != world);
        self.gravity_queue.retain(|k| k.0 != world);
        self.furnaces.retain(|k, _| k.0 != world);
        self.brewers.retain(|k, _| k.0 != world);
        self.jukebox_sounds.retain(|k, _| k.0 != world);
        self.redstone.forget_world(world);
    }

    fn players_in(&self, world: usize) -> Vec<SessionId> {
        self.players.iter().filter(|(_, p)| p.world == world).map(|(s, _)| *s).collect()
    }

    /// Sends every chunk around the players of a world again.
    pub(crate) fn resend_world(&mut self, world: usize) {
        for sid in self.players_in(world) {
            if let Some(p) = self.players.get_mut(&sid) {
                p.sent.clear();
                p.ext.bare.clear();
                p.queue.clear();
                p.center = None;
            }
            self.update_view(sid);
        }
    }

    /// The world is again what is on disk: changes, items and mobs since then are gone.
    pub(crate) fn reset_world(&mut self, world: usize) -> Result<(), String> {
        if self.worlds.worlds[world].autosave {
            return Err("autosave is on in this world: there is nothing to go back to".into());
        }
        for sid in self.players_in(world) {
            self.close_container(sid, true);
        }
        self.clear_entities(world);
        self.forget_world_work(world);
        self.worlds.worlds[world].reset();
        self.resend_world(world);
        Ok(())
    }

    /// A world by name, opened now when it is only a folder in `worlds/` (copied there while the
    /// server runs, or left out of `load-worlds`).
    pub(crate) fn open_world(&mut self, name: &str) -> Result<usize, String> {
        if let Some(i) = self.world_index(name) {
            return Ok(i);
        }
        let folder = self.worlds.folders().into_iter().find(|f| f.eq_ignore_ascii_case(name)).ok_or("não existe essa pasta em worlds/")?;
        let i = self.worlds.load_world(&folder)?;
        self.world_news(&folder, true);
        self.broadcast_available_commands();
        Ok(i)
    }

    /// Tells the plugins that a world was loaded or unloaded.
    pub(crate) fn world_news(&mut self, folder: &str, loaded: bool) {
        self.plugin_event_all(serde_json::json!({"event": "world", "world": folder, "loaded": loaded}));
    }

    /// Closes a world; whoever is in it goes to the default one.
    pub(crate) fn unload_world(&mut self, world: usize) -> Result<(), String> {
        if world == self.worlds.default {
            return Err("the default world cannot be unloaded".into());
        }
        // still joining: their chunks come from this world
        if self.players.values().any(|p| p.world == world && p.state != State::Spawned) {
            return Err("a player is joining this world".into());
        }
        for sid in self.players_in(world) {
            self.close_container(sid, true);
            self.switch_world(sid, self.worlds.default);
        }
        if self.worlds.worlds[world].autosave {
            self.save_mobs();
        }
        self.clear_entities(world);
        self.mobs.retain(|m| m.world != world);
        self.reindex();
        self.puppets.retain(|p| p.world != world);
        self.forget_world_work(world);
        self.world_rules.remove(&world);
        for p in self.players.values_mut() {
            if p.spawn_point.is_some_and(|(w, _)| w == world) {
                p.spawn_point = None;
            }
        }
        let folder = self.worlds.worlds[world].folder.clone();
        self.worlds.worlds[world].close(&self.gd)?;
        self.world_news(&folder, false);
        Ok(())
    }

    pub(crate) fn mark_temporary(&self, folder: &str) {
        let _ = std::fs::write(self.worlds.root.join(folder).join(MADE_BY_PLUGIN), "");
    }

    /// Deletes the folder of an unloaded world that a plugin made.
    pub(crate) fn delete_world(&mut self, folder: &str) -> Result<(), String> {
        ceres_world::valid_folder(folder)?;
        if self.world_index(folder).is_some() {
            return Err("unload the world first".into());
        }
        let dir = self.worlds.root.join(folder);
        if !dir.join(MADE_BY_PLUGIN).is_file() {
            return Err("only worlds made by plugins can be deleted".into());
        }
        std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())
    }
}
