//! What each plugin costs, event by event: `/timings [seconds]`, `/timings save` and the Plugins tab
//! of the console. It is always on: an event of a plugin costs far more than looking at the clock.
//!
//! The time of an event is all the server did because of it (blocks, messages, teleports...), except
//! what other plugins did in between: that is theirs.

use super::commands::{Sender, strip_colors};
use super::*;
use crate::lang::{number, tr};

/// seconds kept
pub(crate) const KEEP: usize = 600;

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub(crate) struct Cost {
    pub time: Duration,
    pub calls: u64,
    pub worst: Duration,
}

impl Cost {
    pub(crate) fn join(&mut self, o: &Cost) {
        self.time += o.time;
        self.calls += o.calls;
        self.worst = self.worst.max(o.worst);
    }
}

type ByEvent = Vec<(String, Cost)>;

fn entry<'a>(list: &'a mut ByEvent, event: &str) -> &'a mut Cost {
    let i = list.iter().position(|(n, _)| n == event).unwrap_or_else(|| {
        list.push((event.to_string(), Cost::default()));
        list.len() - 1
    });
    &mut list[i].1
}

#[derive(Default)]
pub(crate) struct Costs {
    now: ByEvent,
    /// the last seconds, oldest first
    kept: std::collections::VecDeque<ByEvent>,
}

impl Costs {
    pub(crate) fn add(&mut self, event: &str, took: Duration) {
        entry(&mut self.now, event).join(&Cost { time: took, calls: 1, worst: took });
    }

    pub(crate) fn second_over(&mut self) {
        if self.kept.len() >= KEEP {
            self.kept.pop_front();
        }
        self.kept.push_back(std::mem::take(&mut self.now));
    }

    /// The last seconds: all of it, and each event, the most expensive first.
    pub(crate) fn last(&self, seconds: usize) -> (Cost, ByEvent) {
        let (mut all, mut events) = (Cost::default(), ByEvent::new());
        for (event, cost) in self.kept.iter().skip(self.kept.len().saturating_sub(seconds)).flatten() {
            all.join(cost);
            entry(&mut events, event).join(cost);
        }
        events.sort_by_key(|(_, c)| std::cmp::Reverse(c.time));
        (all, events)
    }
}

fn ms(t: Duration) -> f32 {
    t.as_secs_f32() * 1000.0
}

/// The colour of so many milliseconds of a tick of 50.
fn colour(ms: f32) -> &'static str {
    if ms >= 5.0 { "§c" } else if ms >= 1.0 { "§e" } else { "§a" }
}

impl Server {
    pub(crate) fn timings_second(&mut self) {
        for p in &mut self.plugins.list {
            p.costs.second_over();
        }
    }

    pub(crate) fn timings_text(&self, seconds: usize) -> String {
        let (took, ticks, tps, work, worst, stages) = self.metrics.span(seconds);
        let (secs, ticks) = (took.as_secs_f32().max(0.001), ticks.max(1) as f32);
        let row = |name: &str, c: &Cost| {
            let each = ms(c.time) / ticks;
            tr!(
                "{}{name:<26}{} ms por tick§7 | {}% | pior {} ms | {}/s",
                "{}{name:<26}{} ms a tick§7 | {}% | worst {} ms | {}/s",
                colour(each),
                number(each, 2),
                number(each * 2.0, 1),
                number(ms(c.worst), 1),
                number(c.calls as f32 / secs, 1),
            )
        };
        let mut out = vec![tr!(
            "§6Últimos {} s:§f {} TPS§7, cada tick usa {} ms dos 50 (pior {} ms)",
            "§6Last {} s:§f {} TPS§7, each tick uses {} ms of its 50 (worst {} ms)",
            number(secs, 0),
            number(tps, 2),
            number(work, 1),
            number(worst, 1),
        )];
        let mut plugins: Vec<_> = self.plugins.list.iter().filter(|p| p.enabled).map(|p| (p, p.costs.last(seconds))).collect();
        plugins.sort_by_key(|(_, (all, _))| std::cmp::Reverse(all.time));
        out.push(tr!("§6Plugins:", "§6Plugins:"));
        if plugins.is_empty() {
            out.push(tr!("§7  nenhum ligado", "§7  none enabled"));
        }
        for (p, (all, events)) in &plugins {
            out.push(row(&p.name, all));
            // what takes nothing is not told, unless it was slow once
            let told = |c: &Cost| ms(c.time) / ticks >= 0.005 || ms(c.worst) >= 5.0;
            for (event, c) in events.iter().filter(|(_, c)| told(c)).take(6) {
                out.push(row(&format!("  on_{event}"), c));
            }
        }
        out.push(tr!("§6Servidor§7 (os plugins contam dentro da parte que os chamou):", "§6Server§7 (plugins count inside the part that called them):"));
        for (name, time, calls) in stages.iter().filter(|(n, ..)| *n != "plugin wasm").take(8) {
            out.push(row(name, &Cost { time: *time, calls: *calls, worst: Duration::ZERO }).replace(&tr!(" | pior {} ms", " | worst {} ms", number(0.0, 1)), ""));
        }
        out.join("\n")
    }

    /// `/timings [seconds | save]`
    pub(crate) fn cmd_timings(&mut self, sender: Sender, args: &[&str]) {
        if matches!(args.first(), Some(&("save" | "salvar"))) {
            let text = strip_colors(&self.timings_text(KEEP));
            let path = format!("timings/{}.txt", crate::clock::stamp());
            let done = std::fs::create_dir_all("timings").and_then(|_| std::fs::write(&path, text + "\n"));
            let msg = match done {
                Ok(()) => tr!("§aRelatório gravado em {path}.", "§aReport written to {path}."),
                Err(e) => tr!("§cNão deu para gravar {path}: {e}", "§cCould not write {path}: {e}"),
            };
            return self.reply(sender, &msg);
        }
        let seconds = args.first().and_then(|a| a.parse().ok()).unwrap_or(60).clamp(1, KEEP);
        let text = self.timings_text(seconds);
        self.reply(sender, &text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seconds_add_up_and_old_ones_are_forgotten() {
        let mut c = Costs::default();
        for s in 0..KEEP + 5 {
            c.add("move", Duration::from_millis(2));
            c.add("move", Duration::from_millis(if s == 0 { 900 } else { 4 }));
            c.add("chat", Duration::from_millis(1));
            c.second_over();
        }
        let (all, events) = c.last(10);
        assert_eq!((all.calls, all.time), (30, Duration::from_millis(70)));
        assert_eq!(events[0], ("move".into(), Cost { time: Duration::from_millis(60), calls: 20, worst: Duration::from_millis(4) }));
        assert_eq!(c.last(KEEP * 2).0.worst, Duration::from_millis(4), "the slow one is gone");
    }
}
