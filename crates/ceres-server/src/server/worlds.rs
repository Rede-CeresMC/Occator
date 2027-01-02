//! Worlds as plugins use them: loaded and unloaded while the server runs, copied from a template,
//! and put back as they were after a match.

use super::*;
use crate::lang::tr;

/// A command that waits for a world another thread is opening.
pub(crate) struct AwaitingWorld {
    folder: String,
    sender: commands::Sender,
    line: String,
    since: Instant,
    told: bool,
}

/// Left in the folders plugins make, the only ones a plugin may delete.
pub(super) const MADE_BY_PLUGIN: &str = ".occator-temp";

impl Server {
    /// Removes everything that lives in a world but its players.
    pub(crate) fn clear_entities(&mut self, world: usize) {
        self.things_go(world);
        let mobs: Vec<i64> = self.mobs.iter().filter(|e| e.world == world).map(|e| e.entity_id).collect();
        for eid in mobs {
            self.tell_world(world, &protocol::remove_actor(eid));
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

    /// Removes what is loose in a box (items, experience, arrows, pearls, falling blocks), both corners
    /// included, and what its liquids were about to do. Mobs and what plugins put there stay. For a map with
    /// many matches: one ends without touching the others. `only`: "items", "xp", "projectiles" or "falling".
    pub(crate) fn clear_loose(&mut self, world: usize, lo: [i32; 3], hi: [i32; 3], only: Option<&str>) -> usize {
        let is = |kind: &str| only.is_none_or(|o| o == kind);
        let within = |w: usize, p: [f32; 3]| w == world && (0..3).all(|i| p[i] >= lo[i] as f32 && p[i] < hi[i] as f32 + 1.0);
        let mut gone = Vec::new();
        self.items.retain(|e| !is("items") || !within(e.world, e.pos) || { gone.push(e.entity_id); false });
        self.xp_orbs.retain(|e| !is("xp") || !within(e.world, e.at()) || { gone.push(e.entity_id); false });
        self.projectiles.retain(|e| !is("projectiles") || !within(e.world, e.at()) || { gone.push(e.eid()); false });
        self.mob_projectiles.retain(|e| !is("projectiles") || !within(e.world, e.pos) || { gone.push(e.entity_id); false });
        self.falling.retain(|e| !is("falling") || !within(e.world, e.at()) || { gone.push(e.eid()); false });
        self.liquid_queue.retain(|(w, p), _| only.is_some() || !within(*w, p.map(|v| v as f32)));
        gone.iter().for_each(|eid| self.thing_goes(*eid));
        gone.len()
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

    /// The world a command names. When it is only a folder in `worlds/` (copied there while the server
    /// runs, or left out of `load-worlds`) another thread opens it, however big it is, and the
    /// command runs again when it is open: until then, None.
    pub(crate) fn world_for_command(&mut self, name: &str, sender: commands::Sender, line: &str) -> Result<Option<usize>, String> {
        if let Some(i) = self.world_index(name) {
            return Ok(Some(i));
        }
        let folder = self.worlds.folders().into_iter().find(|f| f.eq_ignore_ascii_case(name)).ok_or("não existe essa pasta em worlds/")?;
        self.worlds.open_aside(&folder)?;
        self.awaiting_world.push(AwaitingWorld { folder, sender, line: line.to_string(), since: Instant::now(), told: false });
        Ok(None)
    }

    /// Worlds that finished opening, and the commands that waited for them.
    pub(crate) fn tick_opening_worlds(&mut self) {
        let mut failed = Vec::new();
        for (folder, done) in self.worlds.opened() {
            match done {
                Ok(_) => {
                    self.world_news(&folder, true);
                    // a folder that was just copied there: its name was in no list yet
                    if self.awaiting_world.iter().any(|w| w.folder == folder) {
                        self.broadcast_available_commands();
                    }
                }
                Err(e) => {
                    if !self.awaiting_world.iter().any(|w| w.folder == folder) {
                        eprintln!("[Worlds] {folder}: {e}");
                    }
                    failed.push((folder, e));
                }
            }
        }
        if self.awaiting_world.is_empty() {
            return;
        }
        for mut w in std::mem::take(&mut self.awaiting_world) {
            if matches!(w.sender, commands::Sender::Player(sid) if !self.players.contains_key(&sid)) {
                continue;
            }
            let folder = &w.folder;
            // (a plugin may have opened it meanwhile)
            if self.world_index(folder).is_some() {
                self.run_builtin(w.sender, &w.line);
            } else if let Some((_, e)) = failed.iter().find(|(f, _)| f == folder) {
                self.reply(w.sender, &tr!("§cNão deu para abrir {folder}: {e}", "§cCould not open {folder}: {e}"));
            } else {
                if !w.told && w.since.elapsed() >= Duration::from_millis(700) {
                    w.told = true;
                    self.reply(w.sender, &tr!("§7Abrindo o mundo {folder}...", "§7Opening the world {folder}..."));
                }
                self.awaiting_world.push(w);
            }
        }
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
            self.save_mobs(world);
        }
        self.disk.flush(); // the folder may be copied, opened or deleted next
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
