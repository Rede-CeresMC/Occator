//! Occator: entry point.

// println!/eprintln! of this crate go through the shared console (colours, log file)
#[allow(unused_macros)]
macro_rules! println {
    () => { ceres_codec::console::line("", false) };
    ($($t:tt)*) => { ceres_codec::console::line(&format!($($t)*), false) };
}
#[allow(unused_macros)]
macro_rules! eprintln {
    () => { ceres_codec::console::line("", true) };
    ($($t:tt)*) => { ceres_codec::console::line(&format!($($t)*), true) };
}

mod auth;
mod colors;
mod config;
mod crypto;
mod prof;
mod logfile;
mod packs;
mod server;

use ceres_net::{NetherNetServer, RakNetServer, Transport};
use ceres_world::{GameData, WorldManager};
use config::Config;

#[global_allocator]
static MEMORY: mimalloc::MiMalloc = mimalloc::MiMalloc;

fn fail(what: &str, e: impl std::fmt::Display) -> ! {
    eprintln!("{what}: {e}");
    std::process::exit(1);
}

/// Each NetherNet player has a socket and most systems start a program with room for 1024 files:
/// take as many as it may have.
#[cfg(unix)]
fn raise_open_files() {
    unsafe {
        let mut limit = std::mem::zeroed::<libc::rlimit>();
        if libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) == 0 && limit.rlim_cur < limit.rlim_max {
            limit.rlim_cur = limit.rlim_max;
            libc::setrlimit(libc::RLIMIT_NOFILE, &limit);
        }
    }
}
#[cfg(not(unix))]
fn raise_open_files() {}

/// Reads every block of every world in `dir` and tells what was renamed and what nobody knows.
/// The worlds are not changed, but none may be open in a running server.
fn check_maps(gd: &GameData, dir: &std::path::Path) {
    let mut worlds: Vec<_> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|d| d.path()).filter(|d| d.join("level.dat").exists()).collect();
    if dir.join("level.dat").exists() {
        worlds.push(dir.to_path_buf());
    }
    worlds.sort();
    for w in worlds {
        let name = w.file_name().unwrap_or_default().to_string_lossy().to_string();
        let (blocks, mut errors) = match ceres_world::World::open(&w).and_then(|mut w| w.census(gd)) {
            Ok(v) => v,
            Err(e) => {
                println!("[Maps] {name}: {e}");
                continue;
            }
        };
        let total: usize = blocks.values().sum();
        let renamed: usize = blocks.iter().filter(|((saved, now), _)| saved != now).map(|(_, n)| n).sum();
        let unknown = gd.take_unknown_blocks();
        let broken = |b: &str| ["minecraft:info_update", "minecraft:info_update2", "minecraft:unknown", "minecraft:reserved6"].contains(&b.split('|').next().unwrap_or(b));
        println!("[Maps] {name}: {total} blocks, {renamed} from older versions, {} without a match, {} chunks not read", unknown.len(), errors.len());
        if std::env::var_os("CERES_DEBUG").is_some() {
            for ((saved, now), n) in blocks.iter().filter(|((saved, now), _)| saved != now) {
                println!("    {n:7} {saved} -> {now}");
            }
        }
        for ((saved, _), n) in blocks.iter().filter(|((_, now), _)| broken(now)) {
            println!("    saved broken in the map itself: {n} x {saved}");
        }
        for u in unknown {
            println!("    no match: {u}");
        }
        errors.sort();
        errors.dedup();
        for e in errors {
            println!("    {e}");
        }
    }
}

fn main() {
    raise_open_files();
    colors::init();
    ceres_codec::console::set_sink(colors::print);
    logfile::init();
    let started = std::time::Instant::now();
    let root = std::env::current_dir().expect("cwd");
    let cfg = Config::load(&root.join("server.properties"));

    println!(
        "Occator {} for Minecraft: Bedrock Edition {} (protocols {}, {} and {})",
        env!("CARGO_PKG_VERSION"),
        ceres_protocol::compat::VERSIONS,
        ceres_protocol::compat::NEWEST,
        ceres_protocol::PROTOCOL,
        ceres_protocol::compat::OLDEST
    );

    if cfg.allow_unverified_ops {
        eprintln!(
            "[Server] WARNING: allow-unverified-ops is on: anyone who joins with a name from ops.txt is an operator"
        );
    }

    let mods = ceres_world::mods::install(ceres_world::mods::Mods::load_with_plugins(&root.join(ceres_world::mods::DIR), &root.join("plugins")));
    for e in &mods.errors {
        eprintln!("[Mods] {e}");
    }
    if !mods.names.is_empty() {
        println!(
            "[Mods] {}: {} items, {} blocks, {} mobs",
            mods.names.join(", "),
            mods.items.len(),
            mods.blocks.len(),
            mods.entities.len()
        );
    }

    let gd = GameData::load_with(&root.join("data"), mods).unwrap_or_else(|e| fail("Failed to load vanilla data", e));
    println!(
        "[Data] {} block states, {} block definitions, {} items, {} creative items",
        gd.block_ids.len(),
        gd.block_definition_count,
        gd.items_by_id.len(),
        gd.creative_item_count
    );

    // occator check-maps [folder of worlds]: which saved blocks this version does not have
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "check-maps") {
        return check_maps(&gd, std::path::Path::new(args.get(1).map_or("worlds", |s| s.as_str())));
    }

    let worlds = WorldManager::load_all(&root.join("worlds"), &cfg.level_name, &|name| cfg.loads_world(name), cfg.spread_worlds, &gd)
        .unwrap_or_else(|e| fail("Failed to load worlds", e));

    let addr: std::net::SocketAddr = format!("{}:{}", cfg.server_ip, cfg.port).parse().unwrap();
    let rak = RakNetServer::bind(addr, 1).unwrap_or_else(|e| fail(&format!("Failed to bind {addr}/udp"), e));
    println!("[Net] RakNet listening on {addr} (UDP)");
    let mut transports: Vec<Box<dyn Transport>> = vec![Box::new(rak)];
    // NetherNet session ids start high so they never collide with RakNet ones
    ceres_net::nethernet::set_require_identity(cfg.nethernet_require_identity);
    ceres_net::nethernet::set_udp_ports(cfg.nethernet_udp_ports.0, cfg.nethernet_udp_ports.1);
    ceres_net::nethernet::set_public_ip(&cfg.nethernet_public_ip);
    ceres_net::set_log_sink(logfile::log);
    if let Some((cert, key)) = &cfg.nethernet_tls {
        match ceres_net::nethernet::set_certificate(&root.join(cert), &root.join(key)) {
            Ok(()) => println!("[Net] NetherNet answers HTTPS with {cert}"),
            Err(e) => eprintln!("[Net] NetherNet without HTTPS: {e}"),
        }
    }
    match cfg.nethernet.then(|| NetherNetServer::start(addr, 1 << 40, &worlds.worlds[worlds.default].display_name, cfg.gamemode)) {
        None => println!("[Net] NetherNet off (nethernet=off in server.properties)"),
        Some(Ok(n)) => {
            println!("[Net] NetherNet signalling on {addr} (TCP/HTTP), media on UDP {}-{}", cfg.nethernet_udp_ports.0, cfg.nethernet_udp_ports.1);
            transports.push(Box::new(n));
        }
        Some(Err(e)) => eprintln!("[Net] NetherNet disabled: failed to bind {addr}/tcp: {e}"),
    }
    ctrlc::set_handler(|| server::SHUTDOWN.store(true, std::sync::atomic::Ordering::SeqCst))
        .unwrap_or_else(|e| eprintln!("[Server] Ctrl+C handler not installed: {e}"));
    println!("Done ({:.3}s)! Type \"help\" for commands.", started.elapsed().as_secs_f64());

    // Mojang's login keys are fetched in the background; logins verify once they are loaded
    let auth_keys = auth::spawn_key_fetcher(ceres_protocol::NEWEST_VERSION);
    if !cfg.xbox_auth {
        eprintln!("[Server] WARNING: xbox-auth is off: anyone can join with any name");
    }
    server::Server::new(cfg, gd, worlds, transports, auth_keys).run();
}
