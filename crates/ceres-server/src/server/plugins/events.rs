//! Delivering events. Two kinds:
//! - news (`plugin_event`, `plugin_event_all`): queued, delivered when no plugin is running;
//! - questions (`plugins_ask`, `plugins_allow`): asked on the spot, and a plugin may cancel them or
//!   change their fields. When a plugin's own request causes one, the *other* plugins are asked;
//!   the plugin itself is not (it is busy, and it already knows).

use super::*;

/// events one event may cause in a chain (a menu replaced by another closes the first...)
const MAX_EVENT_CHAIN: usize = 4096;
/// questions inside questions (plugin A hurts a player, B answers by hurting another...)
const MAX_DEPTH: usize = 8;
/// Frequent events: only for the plugins that asked for them (`listen`).
const OPT_IN: [&str; 19] = ["mob_spawn", "mob_hurt", "mob_death", "xp", "smelt", "brew", "drive", "block_punch", "pickup", "move", "swing", "toggle", "held_item", "inventory", "heal", "effect", "block_change", "title", "tip"];

type Fields = serde_json::Map<String, Value>;

impl Server {
    pub(crate) fn wants(&self, idx: usize, kind: &str) -> bool {
        self.plugins.list.get(idx).is_some_and(|p| p.enabled && !p.unused.contains(kind) && (!OPT_IN.contains(&kind) || p.listen.contains(kind)))
    }

    /// The plugins that do not want this event of a player because of the world they are in.
    fn not_from_here(&self, kind: &str, event: &Value) -> Vec<usize> {
        let some = |p: &LoadedPlugin| p.enabled && p.not_from.contains_key(kind);
        if !self.plugins.list.iter().any(some) {
            return Vec::new();
        }
        let player = event["player"].as_str().and_then(|n| self.player_by_name(n)).and_then(|s| self.players.get(&s));
        let Some(world) = player.map(|p| &self.worlds.worlds[p.world].folder) else { return Vec::new() };
        self.plugins.list.iter().enumerate().filter(|(_, p)| p.not_from.get(kind).is_some_and(|w| w.contains(world))).map(|(i, _)| i).collect()
    }

    /// Whether any plugin would get this event (to skip building it).
    pub(crate) fn any_listener(&self, kind: &str) -> bool {
        (0..self.plugins.list.len()).any(|i| self.wants(i, kind))
    }

    /// Queues an event for a plugin and delivers everything queued.
    pub(crate) fn plugin_event(&mut self, idx: usize, mut event: Value) {
        self.event_to_plugins(&mut event);
        self.plugins.queue.push_back((idx, event));
        self.drain_plugin_queue();
    }

    /// Event for every enabled plugin.
    pub(crate) fn plugin_event_all(&mut self, mut event: Value) {
        self.event_to_plugins(&mut event);
        let kind = event["event"].as_str().unwrap_or_default().to_string();
        let out = self.not_from_here(&kind, &event);
        for idx in 0..self.plugins.list.len() {
            if self.wants(idx, &kind) && !out.contains(&idx) {
                self.plugins.queue.push_back((idx, event.clone()));
            }
        }
        self.drain_plugin_queue();
    }

    /// Event for every plugin but the one that caused it.
    pub(super) fn plugin_event_others(&mut self, from: &str, event: Value) {
        for idx in 0..self.plugins.list.len() {
            if self.wants(idx, event["event"].as_str().unwrap_or_default()) && self.plugins.list[idx].name != from {
                self.plugins.queue.push_back((idx, event.clone()));
            }
        }
        self.drain_plugin_queue();
    }

    /// Asks one plugin something and waits for its answer.
    pub(super) fn ask_plugin(&mut self, idx: usize, event: &Value) -> Result<Value, String> {
        let name = self.plugins.list[idx].name.clone();
        if self.plugins.list[idx].rt.is_none() {
            return Err(format!("{name} is busy: it is waiting for an answer itself"));
        }
        if self.plugins.depth >= MAX_DEPTH {
            return Err("too many questions inside questions".into());
        }
        let outcome = self.deliver_now(idx, event).ok_or_else(|| format!("{name} failed"))?;
        match outcome.set.get("error").and_then(Value::as_str) {
            Some(e) => Err(e.to_string()),
            None => Ok(outcome.set.get("answer").cloned().unwrap_or(Value::Null)),
        }
    }

    fn drain_plugin_queue(&mut self) {
        if self.plugins.depth > 0 {
            return; // caused by a plugin request: delivered by the outer loop
        }
        let mut delivered = 0;
        while let Some((idx, event)) = self.plugins.queue.pop_front() {
            delivered += 1;
            if delivered > MAX_EVENT_CHAIN {
                eprintln!("[Plugins] too many chained events, the rest were dropped");
                self.plugins.queue.clear();
                break;
            }
            self.deliver_now(idx, &event);
        }
    }

    /// Delivers one event. None when it could not be delivered.
    fn deliver_now(&mut self, idx: usize, event: &Value) -> Option<host::Outcome> {
        let kind = event["event"].as_str().unwrap_or_default();
        let is_disable = kind == "disable";
        let p = self.plugins.list.get_mut(idx)?;
        if !p.enabled && !is_disable {
            return None;
        }
        let mut rt = p.rt.take()?; // None: this plugin is the one running
        let bytes = serde_json::to_vec(event).unwrap_or_default();
        self.plugins.depth += 1;
        let before = std::mem::take(&mut self.plugins.inside);
        let started = Instant::now();
        let server: *mut Server = self;
        let result = crate::prof::time("plugin wasm", || rt.deliver(server, idx, &bytes));
        let took = started.elapsed();
        self.plugins.depth -= 1;
        let own = took.saturating_sub(std::mem::replace(&mut self.plugins.inside, before + took));
        if self.plugins.depth == 0 {
            self.plugins.inside = Duration::ZERO;
        }
        let p = self.plugins.list.get_mut(idx)?;
        p.rt = Some(rt);
        p.costs.add(kind, own);
        // starting takes what it takes; after that, one tick has 50 ms for everybody
        if own >= TICK && !matches!(kind, "enable" | "disable") && p.slow_told.is_none_or(|t| t.elapsed().as_secs() >= 30) {
            p.slow_told = Some(Instant::now());
            let (name, ms) = (&p.name, own.as_millis());
            crate::logfile::log(&crate::lang::tr!(
                "[Plugins] aviso: {name} segurou o servidor por {ms} ms em on_{kind} (veja /timings)",
                "[Plugins] warning: {name} held the server for {ms} ms in on_{kind} (see /timings)"
            ));
        }
        p.events += 1;
        p.busy += took;
        p.slowest = p.slowest.max(took);
        match result {
            Ok(outcome) => Some(outcome),
            Err(e) => {
                let name = p.name.clone();
                eprintln!("[Plugins] {name} failed during {kind:?}: {e}");
                if !is_disable {
                    eprintln!("[Plugins] {name} was disabled");
                    self.plugins.queue.retain(|(i, _)| *i != idx);
                    self.disable_plugin_after_error(idx);
                }
                None
            }
        }
    }

    /// Asks every enabled plugin about something that is about to happen. None: one of them
    /// cancelled it. Otherwise the fields they changed (a later plugin sees the earlier changes).
    pub(crate) fn plugins_ask(&mut self, event: Value) -> Option<Fields> {
        self.plugins_ask_only(event, |_| true)
    }

    /// The same, only to the plugins `to` chooses.
    pub(super) fn plugins_ask_only(&mut self, mut event: Value, to: impl Fn(&LoadedPlugin) -> bool) -> Option<Fields> {
        let kind = event["event"].as_str().unwrap_or_default().to_string();
        let mut set = Fields::new();
        if self.plugins.depth >= MAX_DEPTH {
            return Some(set);
        }
        let mut allowed = true;
        self.event_to_plugins(&mut event);
        let out = self.not_from_here(&kind, &event);
        for idx in 0..self.plugins.list.len() {
            if !self.wants(idx, &kind) || out.contains(&idx) || !to(&self.plugins.list[idx]) {
                continue;
            }
            let Some(outcome) = self.deliver_now(idx, &event) else { continue };
            allowed &= !outcome.cancelled;
            if let Some(e) = event.as_object_mut() {
                e.extend(outcome.set.clone());
            }
            set.extend(outcome.set);
        }
        self.event_answer_to_real(&event, &mut set);
        self.drain_plugin_queue();
        allowed.then_some(set)
    }

    /// A cancellable event (chat, block break/place, attack...): false if a plugin cancelled it.
    pub(crate) fn plugins_allow(&mut self, event: Value) -> bool {
        self.plugins_ask(event).is_some()
    }
}
