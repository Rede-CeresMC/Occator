//! server.properties (same keys as PocketMine-MP / BDS).

use crate::console::Look;
use std::collections::HashMap;
use std::path::Path;

const DEFAULT_PROPERTIES: &str = "\
# language of the server: pt or en
language=LANGUAGE
# what opens on the terminal: auto (the panel), simple (the lines, and one with the numbers) or lines
console=auto
motd=Occator
server-port=19132
max-players=20
gamemode=survival
difficulty=normal
level-name=world
view-distance=10
entity-distance=64
# at most so many mobs per player, the closest ones (0: all)
entity-limit=0
# blocks from which players see each other (0: as far as the chunks they get)
player-distance=0
# at most so many players on the screen of each one, the closest (0: all)
player-limit=200
# with more than so many online, the player list only has those each one meets
player-list-limit=500
white-list=off
pvp=on
keep-inventory=off
survival=off
anticheat=alert
force-resource-packs=on
spawn-animals=on
spawn-monsters=on
mob-griefing=on
# what everybody reads when someone joins or leaves ({player}: the name; empty: nothing)
join-message=§a[+] {player}
quit-message=§c[-] {player}
# off: nobody crawls, as before 1.20.20
crawling=on
plugin-http=off
plugin-mysql=
";

pub struct Config {
    /// pt or en
    pub language: String,
    pub console: Option<Look>,
    pub motd: String,
    /// told to everybody when someone joins or leaves, with {player} (empty: nothing)
    pub join_message: String,
    pub quit_message: String,
    pub port: u16,
    /// address to listen on (0.0.0.0 = every interface; 127.0.0.1 = only this machine, e.g. behind a proxy)
    pub server_ip: String,
    /// NetherNet on/off (off: RakNet only, enough behind a proxy such as WaterdogPE)
    pub nethernet: bool,
    pub max_players: usize,
    pub view_distance: i32,
    /// `view-distance.<world folder>`: chunks seen in that world instead
    pub world_view: HashMap<String, i32>,
    /// blocks from which players see mobs, floating text and the other entities (big ones, further)
    pub entity_distance: f32,
    pub entity_limit: usize,
    /// blocks from which players see each other (0: as far as the chunks they get)
    pub player_distance: f32,
    /// at most so many players on the screen of each one, the closest (0: all)
    pub player_limit: usize,
    /// with more than so many online, the player list only has those each one meets
    pub player_list_limit: usize,
    pub gamemode: i32,
    pub difficulty: i32,
    pub level_name: String,
    pub chunks_per_tick: usize,
    pub white_list: bool,
    pub pvp: bool,
    /// off, alert (tell the staff) or on (also undo)
    pub anticheat: String,
    /// Worlds opened at start, besides the default one (None: every folder in worlds/).
    pub load_worlds: Option<Vec<String>>,
    /// void worlds are put at least 10,000 blocks from each other (see ceres_world, place.rs)
    pub spread_worlds: bool,
    /// Vanilla survival: mobs that appear by themselves, spawners, hunger, plants growing. Off, the
    /// server is a blank base for plugins; each part is still a rule of its own, per world.
    pub survival: bool,
    pub keep_inventory: bool,
    /// players must accept the packs in resource_packs/ to join
    pub force_resource_packs: bool,
    /// animals appear on grass near players
    pub spawn_animals: bool,
    /// zombies appear at night near players
    pub spawn_monsters: bool,
    /// creepers, fireballs and endermen change blocks
    pub mob_griefing: bool,
    /// players crawl where they do not fit standing; off, as before 1.20.20, they stay on their feet
    pub crawling: bool,
    pub max_packets_per_sec: u32,
    /// commands a player may type in a second (0: as many as they want); operators have no limit
    pub max_commands_per_sec: u32,
    pub max_batch_bytes: usize,
    /// Names in ops.txt get operator rights even though logins are not verified yet (anyone can
    /// pick any name). Only for local testing.
    pub allow_unverified_ops: bool,
    /// Verify Xbox Live logins (OpenID token + client data signature) and refuse the ones that fail.
    pub xbox_auth: bool,
    /// proxies (WaterdogPE) that already checked the account: their word for the XUID and address is taken
    pub proxies: Vec<std::net::IpAddr>,
    /// Encrypt verified logins (ECDH + AES-256-CTR); this is what proves the player holds the key
    /// in their Xbox Live token, so a captured login can't be replayed (`auto` = when xbox-auth is on)
    pub encryption: bool,
    /// `encryption=on` without Xbox accounts: with the key the client says is its own
    pub encrypt_unverified: bool,
    /// where one line a second about the server goes (metrics.rs)
    pub metrics: Option<String>,
    /// NetherNet: refuse offers without a signed client identity (`auto` = when xbox-auth is on)
    pub nethernet_require_identity: bool,
    /// NetherNet: UDP ports for the players' WebRTC media (forward them for players from outside)
    pub nethernet_udp_ports: (u16, u16),
    /// NetherNet: public IP to offer (empty: the address the player typed, when public)
    pub nethernet_public_ip: String,
    /// NetherNet: certificate chain and private key (PEM) to answer HTTPS on the server port (empty: HTTP only)
    pub nethernet_tls: Option<(String, String)>,
    /// minutes between automatic backups (0 = off)
    pub backup_interval_minutes: u64,
    /// how many backups to keep
    pub backup_keep: usize,
    /// plugins may make web requests
    pub plugin_http: bool,
    /// database of the plugins, mysql://user:password@host/base (empty: none)
    pub plugin_mysql: String,
}

fn flag(s: &str) -> bool {
    matches!(s.to_ascii_lowercase().as_str(), "on" | "true" | "1" | "yes")
}

impl Config {
    /// Whether a world folder is opened when the server starts.
    pub fn loads_world(&self, folder: &str) -> bool {
        self.load_worlds.as_ref().is_none_or(|l| l.contains(&folder.to_lowercase()))
    }

    /// Reads `path`, creating it with defaults when missing.
    pub fn load(path: &Path) -> Config {
        if !path.exists() {
            let _ = std::fs::write(path, DEFAULT_PROPERTIES.replace("LANGUAGE", crate::lang::of_the_system()));
        }
        Config::parse(&std::fs::read_to_string(path).unwrap_or_default())
    }

    /// What is not in `text` is as usual.
    pub(crate) fn parse(text: &str) -> Config {
        let props: HashMap<String, String> = text
            .lines()
            .map(str::trim)
            .filter(|l| !l.starts_with('#'))
            .filter_map(|l| l.split_once('='))
            .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
            .collect();
        let get = |k: &str, d: &str| props.get(k).cloned().unwrap_or_else(|| d.to_string());

        Config {
            // servers from before there was a choice speak Portuguese
            language: get("language", "pt"),
            console: Look::named(&get("console", "auto")),
            motd: get("motd", "Occator"),
            join_message: get("join-message", "§a[+] {player}"),
            quit_message: get("quit-message", "§c[-] {player}"),
            port: get("server-port", "19132").parse().unwrap_or(19132),
            server_ip: {
                let ip = get("server-ip", "0.0.0.0");
                if ip.parse::<std::net::IpAddr>().is_ok() { ip } else { "0.0.0.0".to_string() }
            },
            nethernet: flag(&get("nethernet", "on")),
            max_players: get("max-players", "20").parse().unwrap_or(20),
            view_distance: get("view-distance", "10").parse().unwrap_or(10).clamp(2, 32),
            world_view: props
                .iter()
                .filter_map(|(k, v)| Some((k.strip_prefix("view-distance.")?.to_lowercase(), v.parse::<i32>().ok()?.clamp(2, 32))))
                .collect(),
            entity_limit: get("entity-limit", "0").parse().unwrap_or(0),
            player_distance: get("player-distance", "0").parse::<f32>().ok().filter(|v| *v > 0.0).map_or(0.0, |v| v.clamp(16.0, 512.0)),
            player_limit: get("player-limit", "200").parse().unwrap_or(200),
            player_list_limit: get("player-list-limit", "500").parse().unwrap_or(500),
            entity_distance: get("entity-distance", "64").parse::<f32>().ok().filter(|v| v.is_finite()).unwrap_or(64.0).clamp(16.0, 512.0),
            gamemode: match get("gamemode", "survival").as_str() {
                "creative" | "1" => 1,
                "adventure" | "2" => 2,
                "spectator" | "3" => 6,
                _ => 0,
            },
            difficulty: match get("difficulty", "normal").as_str() {
                "peaceful" | "0" => 0,
                "easy" | "1" => 1,
                "hard" | "3" => 3,
                _ => 2,
            },
            level_name: get("level-name", "world"),
            chunks_per_tick: 8,
            white_list: flag(&get("white-list", "off")),
            pvp: flag(&get("pvp", "on")),
            anticheat: get("anticheat", "alert"),
            load_worlds: match get("load-worlds", "all").trim() {
                "all" => None,
                list => Some(list.split(',').map(|w| w.trim().to_lowercase()).filter(|w| !w.is_empty()).collect()),
            },
            spread_worlds: flag(&get("spread-worlds", "on")),
            survival: flag(&get("survival", "off")),
            keep_inventory: flag(&get("keep-inventory", "off")),
            force_resource_packs: flag(&get("force-resource-packs", "on")),
            spawn_animals: flag(&get("spawn-animals", "on")),
            spawn_monsters: flag(&get("spawn-monsters", "on")),
            mob_griefing: flag(&get("mob-griefing", "on")),
            crawling: flag(&get("crawling", "on")),
            max_packets_per_sec: get("max-packets-per-sec", "600").parse().unwrap_or(600).max(50),
            max_commands_per_sec: get("max-commands-per-sec", "10").parse().unwrap_or(10),
            max_batch_bytes: get("max-batch-bytes", "2097152").parse().unwrap_or(2 * 1024 * 1024).max(65536),
            allow_unverified_ops: flag(&get("allow-unverified-ops", "off")),
            xbox_auth: flag(&get("xbox-auth", "on")),
            proxies: get("proxies", "")
                .split(',')
                .map(str::trim)
                .filter(|a| !a.is_empty())
                .filter_map(|a| a.parse().map_err(|_| eprintln!("[Config] proxies: {a} is not an address")).ok())
                .collect(),
            nethernet_udp_ports: {
                let v = get("nethernet-udp-ports", "19300-19399");
                let parsed = v.split_once('-').and_then(|(a, b)| Some((a.trim().parse().ok()?, b.trim().parse().ok()?)));
                parsed.filter(|(a, b): &(u16, u16)| *a > 0 && *b >= *a).unwrap_or((19300, 19399))
            },
            nethernet_public_ip: get("nethernet-public-ip", ""),
            nethernet_tls: match (get("nethernet-tls-cert", ""), get("nethernet-tls-key", "")) {
                (cert, _) if cert.is_empty() => None,
                pair => Some(pair),
            },
            backup_interval_minutes: get("backup-interval", "0").parse().unwrap_or(0),
            backup_keep: get("backup-keep", "10").parse().unwrap_or(10).max(1),
            plugin_http: flag(&get("plugin-http", "off")),
            plugin_mysql: get("plugin-mysql", ""),
            encrypt_unverified: !flag(&get("xbox-auth", "on")) && flag(&get("encryption", "auto")),
            metrics: match std::env::var("CERES_METRICS").unwrap_or_else(|_| get("metrics", "off")).trim() {
                "off" | "false" | "no" | "" => None,
                "on" | "true" | "yes" => Some("metrics.jsonl".into()),
                file => Some(file.into()),
            },
            encryption: match get("encryption", "auto").to_ascii_lowercase().as_str() {
                "auto" => flag(&get("xbox-auth", "on")),
                v => flag(v),
            },
            nethernet_require_identity: match get("nethernet-require-identity", "auto").to_ascii_lowercase().as_str() {
                "auto" => flag(&get("xbox-auth", "on")),
                v => flag(v),
            },
        }
    }
}
