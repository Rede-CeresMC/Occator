![Occator: Minecraft: Bedrock Edition server in Rust, where plugins decide the game](site/assets/banner.jpg)

[![Build](https://github.com/Rede-CeresMC/Occator/actions/workflows/build.yml/badge.svg)](https://github.com/Rede-CeresMC/Occator/actions/workflows/build.yml)
[![Docs](https://github.com/Rede-CeresMC/Occator/actions/workflows/pages.yml/badge.svg)](https://rede-ceresmc.github.io/Occator/)
[![Release](https://img.shields.io/github/v/release/Rede-CeresMC/Occator?color=6fb8ff&label=release)](https://github.com/Rede-CeresMC/Occator/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/Rede-CeresMC/Occator/total?color=6fb8ff)](https://github.com/Rede-CeresMC/Occator/releases)
![Minecraft](https://img.shields.io/badge/Bedrock-1.26.50%20%E2%80%93%201.26.70-3c8527)
![Rust](https://img.shields.io/badge/Rust-1.85%2B-b7410e)
[![License](https://img.shields.io/badge/license-GPL--3.0-blue)](LICENSE)

**English** · [Português](README.pt.md) · [Website](https://rede-ceresmc.github.io/Occator/en/index.html) · [Documentation](https://rede-ceresmc.github.io/Occator/en/docs.html) · [Plugins](https://rede-ceresmc.github.io/Occator/en/plugins.html) · [Download](https://rede-ceresmc.github.io/Occator/en/download.html)

Occator is a server for **Minecraft: Bedrock Edition**, written from scratch in Rust. It is a base: it takes care of the network, the worlds, the combat and the cheaters, and **plugins decide how the game works**. Whole game modes already run on it with plugins alone.

> **Where it is:** version 0.2. Every command, menu and permission of two full servers made with it was tried by bots, and the main screens in the original Minecraft. It has not had a long run with many real players yet, and vanilla survival is incomplete and off. Try it and make plugins for it; do not move a server people depend on just yet. [What is missing](https://rede-ceresmc.github.io/Occator/en/roadmap.html).

## Contents

[Start](#start) · [What it does](#what-it-does) · [Performance](#performance) · [Plugins](#plugins) · [Settings](#settings) · [Compatibility](#compatibility) · [Build](#build) · [Tests](#tests) · [How it is organised](#how-it-is-organised) · [Contribute](#contribute) · [About the name](#about-the-name)

## Start

**Linux** (x86-64, Ubuntu 22.04, Debian 12 or newer):

```sh
mkdir occator && cd occator
curl -L https://github.com/Rede-CeresMC/Occator/releases/latest/download/occator-linux-x64.tar.gz | tar xz
./occator
```

**Windows** (10 or 11, 64-bit): get [occator-windows-x64.zip](https://github.com/Rede-CeresMC/Occator/releases/latest/download/occator-windows-x64.zip), unpack it in an empty folder and open `occator.exe`. The program is not signed, so Windows may show a warning.

It asks for a name, a port and a world, and opens in a [panel on the terminal](https://rede-ceresmc.github.io/Occator/en/console.html). There is nothing else to install. In the game, add a server with the address and the port it shows.

![The panel: messages on the left; tick time, players and worlds on the right](site/assets/console-en.png)

## What it does

| | |
|---|---|
| **Plugins that cannot take it down** | Rust compiled to WebAssembly, each one in its own box. One that fails or never ends is switched off and everybody keeps playing. `/reload` swaps the code without a restart. [Guide](https://rede-ceresmc.github.io/Occator/en/getting-started.html) |
| **Anti-cheat that understands lag** | Movement, combat, blocks and packets. Before judging a hit it rebuilds what the attacker had on the screen, so a slow connection is not taken for cheating. [What is checked](https://rede-ceresmc.github.io/Occator/en/anticheat.html) |
| **Mods** | New items, blocks and mobs from a JSON file and your textures. The server makes the resource pack and sends it. [Guide](https://rede-ceresmc.github.io/Occator/en/mods.html) |
| **Worlds** | Vanilla LevelDB, as many as you want at once. Open, create, copy, reset and close them while people play; a folder dropped in `worlds/` needs no restart. Maps from older versions are converted. |
| **Menus and forms** | Chest menus with no chest in the world, button lists, fields, scoreboards, boss bars, NPCs with any skin, floating texts. |
| **Three versions at once** | Players on 1.26.70, 1.26.60 and 1.26.50 in the same world, over RakNet or NetherNet, on the same port. |
| **Safety** | Xbox accounts verified with Microsoft's keys, encryption, limits of packets, commands and logins. It can sit behind a proxy such as WaterdogPE. |
| **Administration** | Permissions with groups, bans by name and address, whitelist, backups on a timer, `/tps`, and `/timings`, a full report of where the time of a tick goes, plugin by plugin. |

## Performance

| Players (bots) | Ticks per second | Work of a tick (of 50 ms) | Processor | Memory |
|---|---|---|---|---|
| 1,000, no plugins | 20.0 | 14.1 ms | 1.6 cores | 692 MB |
| 2,500, no plugins | 20.0 | 37.4 ms | 3.3 cores | 1.2 GB |
| 300 in one lobby, 17 plugins | 20.0 | 11.1 ms | | 374 MB |
| 600 in one lobby, 17 plugins | 20.0 | 24.3 ms | | 490 MB |

Bots that walk, fight, build, talk, come and go, with the ping and the losses of real connections, on one Ryzen 5 5500 that also runs the bots. **They are not real players**: use the numbers to compare versions, and measure your own server. No server can promise 20 ticks a second with any plugin; this one tells you which plugin is the slow one.

[How it is measured](https://rede-ceresmc.github.io/Occator/en/performance.html) · [Making a server and its plugins light, step by step](docs/OTIMIZACAO.md) (in Portuguese)

## Plugins

```rust
use ceres_plugin::*;

#[derive(Default)]
struct Shop;

impl Plugin for Shop {
    fn on_enable(&mut self) {
        register_command("shop", "Opens the shop");
    }

    fn on_command(&mut self, player: &Player, _command: &str, _args: &[String]) {
        let mut menu = Menu::new("shop", "§6Shop", MenuSize::Chest);
        menu.set(13, Item::new("minecraft:diamond").name("§bDiamond").lore(&["§7Click to take one"]));
        player.open_menu(&menu);
    }

    fn on_menu_click(&mut self, player: &Player, menu: &str, slot: u32) {
        if (menu, slot) == ("shop", 13) {
            player.give(&Item::new("minecraft:diamond"));
            player.close_menu();
        }
    }
}

ceres_plugin::plugin!(Shop);
```

Drop the folder in `plugins/` and start the server: it compiles and loads it by itself. A server that only runs ready plugins does not need Rust.

- **Get one:** the [plugin page](https://rede-ceresmc.github.io/Occator/en/plugins.html) shows what people made, straight from GitHub.
- **Make one:** start from [Occator-Plugin-Base](https://github.com/Rede-CeresMC/Occator-Plugin-Base), which already builds and packs the download.
- **Publish it:** a public repository with the topic `occator-plugin` shows up by itself. [What it must have](https://rede-ceresmc.github.io/Occator/en/publish.html).
- **Learn from a big one:** [BedWars, Practice, Rankup and a lobby](plugins-exemplo) are in this repository.

The whole API: [documentation](https://rede-ceresmc.github.io/Occator/en/docs.html) and [rustdoc](https://rede-ceresmc.github.io/Occator/rustdoc/ceres_plugin/index.html).

## Settings

Everything lives in the folder it runs from.

| | |
|---|---|
| `server.properties` | port, distances, limits, messages. [Every option](https://rede-ceresmc.github.io/Occator/en/server.html) |
| `permissions.json`, `ops.txt` | who may do what. [Commands](https://rede-ceresmc.github.io/Occator/en/commands.html) |
| `worlds/`, `plugins/`, `mods/`, `resource_packs/` | what the server loads |
| `plugin_data/` | settings and saves of each plugin |
| `backups/` | copies of worlds and players, made on a timer |

`stop`, Ctrl+C and a plain `kill` save everything before closing.

## Compatibility

| | |
|---|---|
| Minecraft | Bedrock 1.26.70, 1.26.60 and 1.26.50 (protocols 2259, 2225 and 2193): phones, consoles, Windows |
| System | Linux x86-64 (recommended) and Windows 10/11, 64-bit |
| Worlds | vanilla Bedrock (LevelDB) |
| Plugins | Rust, through WebAssembly. Plugins of PocketMine, PowerNukkitX and others do not run here |
| Vanilla survival | `survival=on`, incomplete: for testing |

## Build

Rust 1.85 or newer. The result is one file:

```sh
git clone https://github.com/Rede-CeresMC/Occator
cd Occator
cargo build --release
./target/release/occator
```

## Tests

Bots that speak the protocol of the game, on servers of their own that do not disturb who is playing:

```sh
cargo test                          # the parts
bash tools/run_tests_parallel.sh    # everything the game does
bash tools/run_anticheat.sh         # honest players with lag, and cheaters
bash tools/run_crowd.sh 500 30      # 500 players for 30 seconds
```

## How it is organised

```
crates/
  ceres-codec/      binary buffers, varints and NBT
  ceres-protocol/   Bedrock packets, for each version
  ceres-net/        RakNet and NetherNet (WebRTC)
  ceres-world/      vanilla data and LevelDB worlds
  ceres-worldgen/   world generation
  ceres-plugin/     the plugin API
  ceres-server/     the `occator` program: the game, its rules, the anti-cheat, the panel
plugins-exemplo/    whole servers made with plugins
mods-exemplo/       a mod to copy
data/               vanilla data from bedrock-data (CC0)
docs/               architecture, optimisation, roadmap, references
site/               the website and the plugin page
tools/              the bots
```

[Architecture](docs/ARCHITECTURE.md) · [References](docs/REFERENCES.md): the packet format and many decisions come from other open-source servers.

## Contribute

Found a problem or have an idea? [Open an issue](https://github.com/Rede-CeresMC/Occator/issues). To change the code, read [CONTRIBUTING.md](CONTRIBUTING.md) first. A way to crash the server or get around a permission goes in private: [SECURITY.md](SECURITY.md). What changed in each version: [CHANGELOG.md](CHANGELOG.md).

## About the name

**Occator** (*oh-KAY-tor*) is a crater 92 km wide on the dwarf planet **Ceres**, and in it lies the brightest spot of that world: salt left by brine that rose from below. In Roman mythology he was the god of harrowing, a helper of Ceres, goddess of the harvest. The network that makes this server is **CeresMC**; Occator is the bright spot in it.

## License

[GPL-3.0](LICENSE). The files in `data/` come from [bedrock-data](https://github.com/pmmp/BedrockData) and are CC0, except `data/worldgen/java_blocks.json.gz`, made from the mappings of [Geyser](https://github.com/GeyserMC/mappings) (MIT) and of [Pumpkin](https://github.com/Pumpkin-MC/Pumpkin) (GPL-3.0). Plugins are built with the plugin API, which is GPL-3.0 as well: one you share needs a license compatible with it.

Not an official Minecraft product. Not approved by or associated with Mojang or Microsoft.
