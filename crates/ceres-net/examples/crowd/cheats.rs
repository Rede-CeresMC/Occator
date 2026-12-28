//! Players who cheat, hidden among the others: `cheats=2` makes two of each kind, and `log=<file>` (the
//! server's server.log) says at the end who was caught, how fast, and whether somebody honest was accused.

use crate::bot::{Part, Role};
use std::collections::{BTreeMap, BTreeSet};

macro_rules! cheats {
    ($($name:ident $part:ident $word:literal $checks:expr;)*) => {
        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        pub enum Cheat { $($name),* }
        /// Kind, part it plays, name, and the checks that may catch it.
        pub const CHEATS: &[(Cheat, Role, &str, &[&str])] = &[$((Cheat::$name, Role::$part, $word, &$checks)),*];
    };
}

cheats! {
    // hits from 4.2 blocks
    Reach Fight "reach" ["reach"];
    // bodies half a block larger
    Hitbox Fight "hitbox" ["hitbox", "aura"];
    // hits who is near without looking at them
    Aura Fight "aura" ["aura"];
    // turns the head like a machine
    Aim Fight "aim" ["aim"];
    // 12 clicks a second, always
    Clicker Fight "clicker" ["autoclicker"];
    Speed Fight "speed" ["speed"];
    // nothing pushes it
    Rock Fight "no knockback" ["velocity"];
    // eats without slowing down
    Eater Fight "no slow" ["no_slow", "speed"];
    // 26 ticks a second
    Clock Fight "timer" ["timer"];
    // holds the answers to the confirmations
    Silent Fight "silent" ["no_answers"];
    Fly Lobby "fly" ["fly"];
    // looks where no neck can
    Neck Lobby "bad packets" ["bad_packet"];
    Backwards Lobby "sprint backwards" ["sprint"];
    // places blocks that were never in the hand, and never looked at
    Scaffold Build "scaffold" ["scaffold"];
    // breaks everything around at once
    Nuker Build "nuker" ["nuker", "fast_break"];
    FastBreak Build "fast break" ["fast_break"];
    // clicks blocks 9 blocks away
    Arm Build "long arm" ["block_reach"];
}

/// Gives `each` players of every kind a cheat, far from one another.
pub fn hide(parts: &mut [Part], each: usize) {
    for (cheat, role, name, _) in CHEATS {
        let free: Vec<usize> = parts.iter().enumerate().filter(|(_, p)| p.role == *role && p.cheat.is_none()).map(|(i, _)| i).collect();
        assert!(free.len() >= each * 2, "not enough bots of the part of \"{name}\"");
        for n in 0..each {
            // (a step that does not fall always in the same place of a group)
            let at = (n * free.len() / each + *cheat as usize * 11) % free.len();
            let at = (0..free.len()).map(|k| free[(at + k) % free.len()]).find(|i| parts[*i].cheat.is_none()).unwrap();
            parts[at].cheat = Some(*cheat);
        }
    }
}

/// Seconds of the day of a line of server.log ("[HH:MM:SSZ] ...").
fn clock(line: &str) -> Option<i64> {
    let t = line.strip_prefix('[')?.split('Z').next()?;
    let mut n = t.split(':').map(|v| v.parse::<i64>());
    Some(n.next()?.ok()? * 3600 + n.next()?.ok()? * 60 + n.next()?.ok()?)
}

/// Who was accused of what. True: every cheat was caught and nobody else was accused.
pub fn report(parts: &[Part], log: &str) -> bool {
    let text = std::fs::read_to_string(log).unwrap_or_else(|e| panic!("{log}: {e}"));
    let number = |s: &str| s.strip_prefix("Crowd")?.parse::<usize>().ok().filter(|n| *n < parts.len());
    let mut came: BTreeMap<usize, i64> = BTreeMap::new();
    // by player and check: when it was first
    let mut found: BTreeMap<usize, BTreeMap<String, i64>> = BTreeMap::new();
    for line in text.lines() {
        let Some(at) = clock(line) else { continue };
        if let Some(n) = line.split_once("[Game] ").and_then(|(_, l)| l.split_once(" spawned")).and_then(|(n, _)| number(n)) {
            came.entry(n).or_insert(at);
        }
        let Some((who, what)) = line.split_once("[AntiCheat] ").and_then(|(_, l)| l.split_once(": ")) else { continue };
        let Some(who) = number(who) else { continue };
        found.entry(who).or_default().entry(what.split(' ').next().unwrap_or("").to_string()).or_insert(at);
    }
    println!("\nthe anti-cheat                caught    after   accused of");
    let mut good = true;
    for (cheat, _, name, checks) in CHEATS {
        let who: Vec<usize> = parts.iter().filter(|p| p.cheat == Some(*cheat)).map(|p| p.number).collect();
        let first = |n: &usize| found.get(n)?.iter().filter(|(c, _)| checks.contains(&c.as_str())).map(|(_, t)| *t).min();
        let times: Vec<i64> = who.iter().filter_map(|n| Some((first(n)? - came.get(n)?).rem_euclid(86400))).collect();
        let all: BTreeSet<&str> = who.iter().filter_map(|n| found.get(n)).flat_map(|f| f.keys().map(|c| c.as_str())).collect();
        let after = if times.is_empty() { "-".into() } else { format!("{} s", times.iter().sum::<i64>() / times.len() as i64) };
        println!("  {name:<26} {:>3} of {:<3} {after:>5}   {}", times.len(), who.len(), all.into_iter().collect::<Vec<_>>().join(", "));
        good &= times.len() == who.len();
    }
    let honest = parts.iter().filter(|p| p.cheat.is_none()).count();
    let wrong: Vec<String> = found.iter().filter(|(n, _)| parts[**n].cheat.is_none()).map(|(n, f)| format!("Crowd{n} ({})", f.keys().cloned().collect::<Vec<_>>().join(", "))).collect();
    println!("  honest players accused     {:>3} of {honest}   {}", wrong.len(), wrong.join("; "));
    good && wrong.is_empty()
}
