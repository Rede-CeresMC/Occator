//! A crowd of players made of bots, to see how many a server takes: they do what people do (walk,
//! fight, build, talk, open windows, come and go), send every packet the game sends while doing it, at
//! the same pace, encrypted and compressed, each through a line as bad as those people have, and read
//! everything the server answers. See tools/run_crowd.sh, that prepares a server and runs it.
//!
//!     crowd 127.0.0.1:19132 [bots=100] [seconds=30] [mix=lobby:35,fight:35,build:15,explore:2,idle:13]
//!
//! - `line=real` (default) or `none`: ping, jitter, loss and stalls of home and phone connections;
//! - `lobby-group=80`, `fight-group=8`, `build-group=6`: players of a part that see each other;
//! - `join=80`: at most so many come in each second; `churn=0.002`: the share that leaves (and comes
//!   back) each second; `chat=90`: seconds between one line of chat and the next, of each player;
//! - `waves=<file>`: nobody comes until a line of it says how many come together (`10`), and `stop` ends it
//!   all: to watch a server while people arrive, with `echo 10 >> file`;
//! - `console=<file>`: where the server reads its console, to give items and places to the bots (without
//!   it they stay at the spawn with nothing in their hands);
//! - `pid=<number>` and `metrics=<file>`: the server's process and its `metrics` file, to compare what it
//!   says of itself with what is seen from outside;
//! - `cheats=2`: so many of them cheat in each of the ways of cheats.rs, and `log=<file>`: the server's
//!   server.log, to see who was caught and whether somebody else was accused;
//! - `out=<file>`: the results as JSON; `capture=<file>`: some of each packet, for tools/protocol_check.py.

#![recursion_limit = "256"]

mod bot;
mod capture;
mod cheats;
mod identity;
mod report;
mod wire;

use bot::{Bot, Part, ground, ROLES, Role, Stats};
use ceres_net::{Line, RakNetClient};
use rand::rngs::StdRng;
use rand::{RngExt, SeedableRng};
use std::collections::HashMap;
use std::io::Write;
use std::net::SocketAddr;
use std::os::fd::AsRawFd;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub struct Options(HashMap<String, String>);

impl Options {
    fn read() -> (SocketAddr, Options) {
        let mut args = std::env::args().skip(1);
        let to = args.next().and_then(|a| a.parse().ok()).expect("first the address, as 127.0.0.1:19132");
        let all = args.map(|a| {
            let (k, v) = a.split_once('=').unwrap_or_else(|| panic!("{a}: options are name=value"));
            (k.to_string(), v.to_string())
        });
        (to, Options(all.collect()))
    }

    pub fn text(&self, name: &str) -> Option<&str> {
        self.0.get(name).map(|v| v.as_str()).filter(|v| !v.is_empty())
    }

    fn number<T: std::str::FromStr>(&self, name: &str, default: T) -> T {
        self.text(name).map_or(default, |v| v.parse().unwrap_or_else(|_| panic!("{name}={v}: not a number")))
    }
}

/// A connection like those of the players: fibre, cable, a phone, someone far away.
fn line(rng: &mut StdRng) -> Line {
    let ms = |v: f32| Duration::from_secs_f32(v / 1000.0);
    let (ping, jitter, loss, stall) = match rng.random_range(0..100) {
        0..55 => (rng.random_range(8.0..30.0), rng.random_range(0.5..3.0), rng.random_range(0.0..0.001), 0.0),
        55..85 => (rng.random_range(30.0..80.0), rng.random_range(2.0..12.0), rng.random_range(0.0..0.006), 0.00005),
        85..97 => (rng.random_range(80.0..180.0), rng.random_range(5.0..25.0), rng.random_range(0.001..0.015), 0.0002),
        _ => (rng.random_range(200.0..350.0), rng.random_range(10.0..60.0), rng.random_range(0.005..0.03), 0.0006),
    };
    Line { ping: ms(ping), jitter: ms(jitter), loss, stall }
}

/// Gives every bot a part, a place and a line.
fn cast(bots: usize, o: &Options) -> Vec<Part> {
    let mix = o.text("mix").unwrap_or("lobby:35,fight:35,build:15,explore:2,idle:13");
    let shares: Vec<(Role, f32)> = mix
        .split(',')
        .map(|p| {
            let (name, share) = p.split_once(':').expect("mix=part:share,part:share");
            let role = ROLES.iter().find(|(n, _)| *n == name).unwrap_or_else(|| panic!("no part called {name}")).1;
            (role, share.parse().expect("a share is a number"))
        })
        .collect();
    let total: f32 = shares.iter().map(|s| s.1).sum();
    let groups = [
        (Role::Lobby, o.number("lobby-group", 80usize)),
        (Role::Fight, o.number("fight-group", 8)),
        (Role::Build, o.number("build-group", 6)),
        (Role::Explore, 1000),
        (Role::Idle, o.number("lobby-group", 80)),
    ];
    let real = o.text("line").unwrap_or("real") == "real";
    let chat_every = o.number("chat", 90.0);
    let mut rng = StdRng::seed_from_u64(27);
    let mut parts = Vec::with_capacity(bots);
    let mut place = 0;
    for (i, (role, share)) in shares.iter().enumerate() {
        let count = if i + 1 == shares.len() { bots - parts.len() } else { (bots as f32 * share / total).round() as usize };
        let size = groups.iter().find(|g| g.0 == *role).unwrap().1.max(1);
        for n in 0..count.min(bots - parts.len()) {
            if n % size == 0 {
                place += 1;
            }
            // far enough for nobody to see the next group
            let middle = [(place % 40) as f32 * 600.0 + 0.5, (place / 40) as f32 * 600.0 + 0.5];
            let (dx, dz, range) = match role {
                Role::Build => ((n % size % 3) as f32 * 9.0, (n % size / 3) as f32 * 9.0, 1.0),
                Role::Fight => (rng.random_range(-6.0..6.0f32).round(), rng.random_range(-6.0..6.0f32).round(), 8.0),
                _ => (rng.random_range(-20.0..20.0f32).round(), rng.random_range(-20.0..20.0f32).round(), 22.0),
            };
            parts.push(Part {
                number: parts.len(),
                role: *role,
                home: [middle[0] + dx, 0.0, middle[1] + dz],
                range,
                line: if real { line(&mut rng) } else { Line::default() },
                chat_every,
                cheat: None,
            });
        }
    }
    cheats::hide(&mut parts, o.number("cheats", 0));
    parts
}

/// What the console says when one of them comes in.
fn prepare(part: &Part, first_time: bool) -> Vec<String> {
    let (n, [x, _, z], y) = (part.number, part.home, ground());
    let mut lines = Vec::new();
    if part.role == Role::Explore {
        lines.push(format!("gamemode creative Crowd{n}"));
        lines.push(format!("world wild Crowd{n}"));
        return lines;
    }
    lines.push(format!("spawnpoint Crowd{n} {x} {y} {z}"));
    lines.push(format!("tp Crowd{n} {x} {y} {z}"));
    if first_time {
        lines.extend(bot::kit(part.role).iter().map(|(item, count)| format!("give Crowd{n} {item} {count}")));
    }
    lines
}

/// What the threads share.
pub struct Shared {
    to: SocketAddr,
    /// in the game now, and those the server refused, lost or threw out
    pub playing: AtomicUsize,
    pub lost: AtomicUsize,
    measuring: AtomicBool,
    stop: AtomicBool,
    /// numbers waiting to come in, the last one first
    waiting: Mutex<Vec<(usize, bool)>>,
    churn: f32,
    /// of each one that came in: seconds it took, seconds of them for the world, and its line (ms, % lost)
    entries: Mutex<Vec<(f32, f32, f32, f32)>>,
}

/// Connects those who are waiting, a few at a time and not faster than `per_second`.
fn join_thread(s: &Shared, parts: &[Part], rate: &Mutex<Instant>, gap: Duration, workers: &[Sender<Bot>]) {
    let mut session = 0;
    while !s.stop.load(Relaxed) {
        let next = s.waiting.lock().unwrap().pop();
        let Some((number, _)) = next else {
            std::thread::sleep(Duration::from_millis(20));
            continue;
        };
        let at = {
            let mut next = rate.lock().unwrap();
            let at = (*next).max(Instant::now());
            *next = at + gap;
            at
        };
        std::thread::sleep(at.saturating_duration_since(Instant::now()));
        session += 1;
        match RakNetClient::connect(s.to, Duration::from_secs(15)) {
            Ok(net) => {
                let _ = workers[number % workers.len()].send(Bot::new(net, parts[number].clone(), session));
            }
            Err(e) => {
                if s.lost.fetch_add(1, Relaxed) < 20 {
                    eprintln!("Crowd{number}: {e}");
                }
            }
        }
    }
}

/// Lets in as many as each new line of the file says, all together, until `stop` or its end.
fn waves(s: &Shared, path: &str, bots: usize) {
    let (mut read, mut next) = (0, 0);
    loop {
        let lines: Vec<String> = std::fs::read_to_string(path).unwrap_or_default().lines().skip(read).map(str::to_string).collect();
        read += lines.len();
        for l in lines {
            if l.trim() == "stop" {
                s.stop.store(true, Relaxed);
                return;
            }
            let until = (next + l.trim().parse::<usize>().unwrap_or(0)).min(bots);
            s.waiting.lock().unwrap().splice(0..0, (next..until).rev().map(|n| (n, true)));
            next = until;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Runs some of the bots: takes what comes for them the moment it comes, and gives each one its 20
/// ticks a second, spread over the 50 ms.
fn work(s: &Shared, bots_in: Receiver<Bot>, console: Sender<String>, came: &Mutex<Vec<bool>>) -> (Stats, Vec<(f32, f32)>) {
    let mut stats = Stats::default();
    let mut bots: Vec<Option<Bot>> = Vec::new();
    let mut rng = StdRng::seed_from_u64(rand::random());
    let mut measuring = false;
    let ep = unsafe { libc::epoll_create1(0) };
    let mut ready: Vec<libc::epoll_event> = vec![unsafe { std::mem::zeroed() }; 1024];
    while !s.stop.load(Relaxed) {
        for b in bots_in.try_iter() {
            let at = bots.iter().position(|b| b.is_none()).unwrap_or_else(|| {
                bots.push(None);
                bots.len() - 1
            });
            let mut e = libc::epoll_event { events: libc::EPOLLIN as u32, u64: at as u64 };
            unsafe { libc::epoll_ctl(ep, libc::EPOLL_CTL_ADD, b.net.socket().as_raw_fd(), &mut e) };
            bots[at] = Some(b);
        }
        if s.measuring.load(Relaxed) != measuring {
            measuring = !measuring;
            if measuring {
                stats = Stats::default();
            } else {
                break;
            }
        }
        let n = unsafe { libc::epoll_wait(ep, ready.as_mut_ptr(), ready.len() as i32, 1) };
        for e in ready.iter().take(n.max(0) as usize) {
            if let Some(b) = &mut bots[e.u64 as usize] {
                b.net.receive();
            }
        }
        let now = Instant::now();
        for place in &mut bots {
            let Some(b) = place else { continue };
            b.net.carry();
            if b.net.due(now) {
                let was = b.spawned;
                b.read(&mut stats);
                if b.spawned && !was {
                    s.playing.fetch_add(1, Relaxed);
                    let (all, world) = (b.came.elapsed().as_secs_f32(), b.started.map_or(0.0, |t| t.elapsed().as_secs_f32()));
                    s.entries.lock().unwrap().push((all, world, b.part.line.ping.as_secs_f32() * 1000.0, b.part.line.loss * 100.0));
                    if s.churn > 0.0 {
                        // how long people stay: many leave soon, some stay for hours
                        let stay = -(1.0 - rng.random::<f32>()).ln() / s.churn;
                        b.leave_at = Some(now + Duration::from_secs_f32(stay.clamp(5.0, 100_000.0)));
                    }
                }
                if !b.spawned {
                    b.flush(&mut stats); // the login does not wait for ticks
                }
            }
            if b.ready_at.take_if(|t| now >= *t).is_some() {
                let first = !std::mem::replace(&mut came.lock().unwrap()[b.part.number], true);
                prepare(&b.part, first).into_iter().for_each(|l| {
                    let _ = console.send(l);
                });
            }
            if now >= b.next {
                stats.late.push(now.duration_since(b.next).as_secs_f32() * 1000.0);
                b.next += b.tick_time();
                if now > b.next + Duration::from_millis(500) {
                    b.next = now;
                }
                b.play(&mut stats);
                b.flush(&mut stats);
            }
            let leaves = b.spawned && b.leave_at.is_some_and(|t| now >= t);
            if b.gone.is_none() && !leaves {
                continue;
            }
            let b = place.take().unwrap();
            if b.spawned {
                s.playing.fetch_sub(1, Relaxed);
            }
            match &b.gone {
                Some(why) => {
                    if s.lost.fetch_add(1, Relaxed) < 20 {
                        eprintln!("{}: {why}", b.name);
                    }
                    *stats.why_left.entry(why.clone()).or_default() += 1;
                }
                None => s.waiting.lock().unwrap().insert(0, (b.part.number, false)),
            }
            b.net.close();
        }
    }
    unsafe { libc::close(ep) };
    let lines = bots.iter().flatten().map(|b| (b.part.line.ping.as_secs_f32() * 1000.0, b.part.line.loss)).collect();
    bots.into_iter().flatten().for_each(|b| b.net.close());
    (stats, lines)
}

fn main() {
    let (to, o) = Options::read();
    let bots: usize = o.number("bots", 100);
    let seconds: u64 = o.number("seconds", 30);
    if let Some(path) = o.text("capture") {
        capture::start(path);
    }
    let parts = cast(bots, &o);
    let threads = o.number("threads", std::thread::available_parallelism().map_or(4, |n| n.get() / 2)).clamp(1, bots.max(1));
    let shared = Arc::new(Shared {
        to,
        playing: AtomicUsize::new(0),
        lost: AtomicUsize::new(0),
        measuring: AtomicBool::new(false),
        stop: AtomicBool::new(false),
        waiting: Mutex::new(if o.text("waves").is_some() { Vec::new() } else { (0..bots).rev().map(|n| (n, true)).collect() }),
        churn: o.number("churn", 0.002),
        entries: Default::default(),
    });
    let (console, lines) = channel::<String>();
    let file = o.text("console").map(|p| std::fs::OpenOptions::new().append(true).open(p).expect("console"));
    std::thread::spawn(move || {
        let mut file = file;
        for l in lines {
            if let Some(f) = &mut file {
                let _ = writeln!(f, "{l}");
            }
        }
    });
    if parts.iter().any(|p| p.role == Role::Explore) {
        let _ = console.send("world create wild normal".into());
    }
    let came = Mutex::new(vec![false; bots]);
    let rate = Mutex::new(Instant::now());
    let gap = Duration::from_secs_f32(1.0 / o.number("join", 80.0f32));
    let started = Instant::now();
    let pid = o.text("pid").map(str::to_string);

    let (senders, receivers): (Vec<_>, Vec<_>) = (0..threads).map(|_| channel()).unzip();
    let senders = &senders[..];
    std::thread::scope(|scope| {
        let workers: Vec<_> = receivers
            .into_iter()
            .map(|rx| {
                let (s, console, came) = (&*shared, console.clone(), &came);
                scope.spawn(move || work(s, rx, console, came))
            })
            .collect();
        for _ in 0..8 {
            let (s, parts, rate) = (&*shared, &parts[..], &rate);
            scope.spawn(move || join_thread(s, parts, rate, gap, senders));
        }
        if let Some(path) = o.text("waves") {
            waves(&shared, path, bots);
            return;
        }
        let limit = Duration::from_secs_f32(60.0 + bots as f32 * gap.as_secs_f32() * 3.0);
        let here = |s: &Shared| (s.playing.load(Relaxed), s.lost.load(Relaxed));
        while here(&shared).0 + here(&shared).1 + (bots as f32 * 0.01) as usize <= bots.saturating_sub(1) && started.elapsed() < limit {
            std::thread::sleep(Duration::from_millis(50));
        }
        let joined = started.elapsed().as_secs_f32();
        println!("{} in after {joined:.1} s, {} lost", here(&shared).0, here(&shared).1);
        let mut entries = shared.entries.lock().unwrap().clone();
        entries.sort_by(|a, b| a.0.total_cmp(&b.0));
        let at = |q: f32| entries.get(((entries.len() as f32 - 1.0) * q) as usize).copied().unwrap_or_default();
        println!("to come in: {:.1} s in the middle, {:.1} at 95%, {:.1} at worst", at(0.5).0, at(0.95).0, at(1.0).0);
        for q in [0.5, 0.8, 0.9, 0.95, 1.0] {
            let (all, world, ping, loss) = at(q);
            println!("   at {:3.0}%: {all:.1} s ({world:.1} for the world) with {ping:.0} ms of ping and {loss:.2}% lost", q * 100.0);
        }
        // items and places reach them, the last chunks go out
        std::thread::sleep(Duration::from_secs(o.number("settle", 10)));
        let lost_before = here(&shared).1;
        let before = pid.as_deref().and_then(report::usage);
        let (at, from) = (Instant::now(), report::clock());
        shared.measuring.store(true, Relaxed);
        std::thread::sleep(Duration::from_secs(seconds));
        let after = pid.as_deref().and_then(report::usage);
        let (took, until) = (at.elapsed().as_secs_f32(), report::clock());
        let playing = here(&shared).0;
        shared.measuring.store(false, Relaxed);
        shared.stop.store(true, Relaxed);
        let (mut stats, mut lines) = (Stats::default(), Vec::new());
        for w in workers {
            let (s, l) = w.join().unwrap();
            stats.add(s);
            lines.extend(l);
        }
        let run = report::Run {
            bots,
            playing,
            lost_joining: lost_before,
            lost: here(&shared).1 - lost_before,
            joined,
            took,
            from,
            until,
            outside: before.zip(after),
            lines,
        };
        let mut good = report::print(&run, stats, &o);
        if let Some(log) = o.text("log") {
            good &= cheats::report(&parts, log);
        }
        if !good {
            std::process::exit(1);
        }
    });
}
