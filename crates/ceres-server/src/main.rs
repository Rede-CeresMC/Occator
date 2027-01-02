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

mod args;
mod auth;
mod clock;
mod colors;
mod config;
mod console;
mod crypto;
mod embedded;
mod lang;
mod logfile;
mod memory;
mod packs;
mod prof;
mod server;
mod setup;

use ceres_net::{NetherNetServer, RakNetServer, Transport};
use ceres_world::{GameData, WorldManager};
use config::Config;
use lang::tr;

#[global_allocator]
static MEMORY: memory::Memory = memory::Memory;

fn fail(what: &str, e: impl std::fmt::Display) -> ! {
    eprintln!("{what}: {e}");
    console::stop();
    wait_to_be_read();
    std::process::exit(1);
}

/// On Windows, a double click opens a window that closes with the program: what went wrong would
/// never be seen.
fn wait_to_be_read() {
    #[cfg(windows)]
    {
        let mut list = [0u32; 2];
        // SAFETY: only writes to the memory given
        let alone = unsafe { windows_sys::Win32::System::Console::GetConsoleProcessList(list.as_mut_ptr(), 2) } == 1;
        if alone {
            println!("{}", tr!("Aperte Enter para fechar.", "Press Enter to close."));
            let _ = std::io::stdin().read_line(&mut String::new());
        }
    }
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

/// Where players of the same network find this computer.
fn local_address() -> String {
    // nothing is sent: it only asks the system which way it would go
    let way = std::net::UdpSocket::bind("0.0.0.0:0").and_then(|s| s.connect("192.0.2.1:9").and_then(|_| s.local_addr()));
    way.map_or("127.0.0.1".into(), |a| a.ip().to_string())
}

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
    lang::set(lang::of_the_system());
    let args = args::read();
    ceres_codec::console::set_sink(colors::sink);
    if let Some(dir) = &args.folder {
        let done = std::fs::create_dir_all(dir).and_then(|_| std::env::set_current_dir(dir));
        done.unwrap_or_else(|e| fail(&dir.display().to_string(), e));
    }
    // the questions of the first time, when there is somebody to answer them
    let first = (args.maps.is_none() && console::look(None) != console::Look::Lines && !std::path::Path::new("server.properties").exists())
        .then(|| setup::ask().unwrap_or_else(|e| fail("Setup", e)));
    logfile::init();
    let started = std::time::Instant::now();
    let root = std::env::current_dir().expect("cwd");
    let cfg = Config::load(&root.join("server.properties"));
    lang::set(&cfg.language);
    let typed = match &args.maps {
        None => Some(console::start(console::look(args.look.or(cfg.console)))),
        Some(_) => None,
    };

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

    let data = root.join("data");
    embedded::unpack(&data).unwrap_or_else(|e| fail(&data.display().to_string(), e));
    let gd = GameData::load_with(&data, mods, !cfg.crawling).unwrap_or_else(|e| fail("Failed to load vanilla data", e));
    println!(
        "[Data] {} block states, {} block definitions, {} items, {} creative items",
        gd.block_ids.len(),
        gd.block_definition_count,
        gd.items_by_id.len(),
        gd.creative_item_count
    );

    if let Some(dir) = &args.maps {
        return check_maps(&gd, dir);
    }
    if let Some(first) = first {
        first.make_world(&root.join("worlds").join(&cfg.level_name), &gd).unwrap_or_else(|e| fail("Failed to make the world", e));
    }

    let worlds = WorldManager::load_all(&root.join("worlds"), &cfg.level_name, &|name| cfg.loads_world(name), cfg.spread_worlds, &gd)
        .unwrap_or_else(|e| fail("Failed to load worlds", e));

    let addr: std::net::SocketAddr = format!("{}:{}", cfg.server_ip, cfg.port).parse().unwrap();
    let rak = RakNetServer::bind(addr, 1).unwrap_or_else(|e| {
        if e.kind() == std::io::ErrorKind::AddrInUse {
            eprintln!(
                "{}",
                tr!(
                    "[Server] a porta {} já está em uso: feche o outro servidor ou mude server-port no server.properties",
                    "[Server] port {} is in use: close the other server or change server-port in server.properties",
                    cfg.port
                )
            );
        }
        fail(&format!("Failed to bind {addr}/udp"), e)
    });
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
    let at = if cfg.server_ip == "0.0.0.0" { local_address() } else { cfg.server_ip.clone() };
    println!("{}", tr!("[Server] para entrar: {at}, porta {}", "[Server] to join: {at}, port {}", cfg.port));
    println!("Done ({:.3}s)! Type \"help\" for commands.", started.elapsed().as_secs_f64());

    // Mojang's login keys are fetched in the background; logins verify once they are loaded
    let auth_keys = auth::spawn_key_fetcher(ceres_protocol::NEWEST_VERSION);
    if !cfg.xbox_auth {
        eprintln!("[Server] WARNING: xbox-auth is off: anyone can join with any name");
    }
    server::Server::new(cfg, gd, worlds, transports, auth_keys, typed.unwrap_or_else(|| std::sync::mpsc::channel().1)).run();
}
