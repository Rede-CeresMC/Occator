# Changelog

The version goes up when something is added (0.**x**.0) or only fixed (0.0.**x**). Until 1.0, a version that adds may also change the plugin API; what breaks is said here.

## 0.4.0 (January 2027)

What [WorldEdit](https://github.com/Rede-CeresMC/Occator-WorldEdit) needed, for every plugin.

### New

- Plugins: whole sections of a world read and written at once (`World::read_section`, `write_section`), with their water, biomes and what the chests and signs hold; a million blocks in about a third of a second.
- Plugins: blocks by number, turned, mirrored and translated from and to Java (`blocks::find`, `turn`, `from_java`).
- Plugins: the world as it was made, a tree before it is placed, and a backup opened beside the world (`read_fresh_section`, `World::grow`, `open_backup`).
- Plugins: lines and boxes only one player sees (`Player::draw`), and whole buildings before they are in the world, moved with one call (`Player::show_preview`).
- Plugins: commands that read their words by themselves (`Command::free`), names like `//set`, and a permission written `a|b`, where one of them is enough.
- Plugins: `on_item_use_on` says the block and the side that were clicked; `Player::language`; files that are not text (`Storage::read_bytes`), the big ones read by another thread (`read_bytes_later`).
- Trees and other features of Java work in every server, without files of the game.

### Lighter

- Menus of 54 slots open with the click: the chest is ready before it is needed (`expect_menu` for the first one). The page of a menu that is open changes without closing it.
- A preview that moves is on the screen again in half the time, and the files plugins write are compressed outside the tick.
- The memory of a plugin grows without being copied (Linux).

### Fixed

- Biomes changed in a world are saved and shown with the right number.
- The network numbers of the panel and of `/metrics` count the players who came in by NetherNet: they said 0 KB/s.

## 0.3.0 (January 2027)

Fixes for backups, and entities and animations that plugins can direct.

### New

- Plugins: entities that sit, sleep, eat, hop, swim and move their legs (`Pose`), jump (`entity.jump`), have a name only for who aims at them (`name_near`) and a body of their own size (`size`).
- Plugins: animations that repeat, and animations on players (`animate_loop`, `player.animate`); whoever comes near later sees them too.
- Plugins: harmless fireworks with real rockets (`World::firework`), particles of an item, and a number the packs read on a player (`mark_variant`), for capes and wings a skin cannot hold.
- BedWars: cages made of seven blocks (`design:`), like a little house.
- Load test: `waves=<file>` lets bots in by groups while you watch, and the bots' skins look like people.

### Fixed

- After a plugin deleted a world (the copy of an arena, say), every backup failed until a restart.
- A backup that had to start over could write over a file of the live world.
- On Windows, worlds that came from a Git repository did not open: Git changes the end of the lines of one of their files.
- After a teleport, the others kept seeing the player turned the old way until they moved.
- The large burst of a firework made no sound.
- Sleeping, captains of a raid and the stunned ravager used the flag of something else.

## 0.2.0 (January 2027)

The first version with ready-made files. Two full servers made with Occator were gone through command by command, menu by menu and rank by rank, by bots and in the original Minecraft; most of what follows came out of that.

### New

- `[+] Name` and `[-] Name` when someone joins or leaves. The text is yours: `join-message` and `quit-message`, or `set_join_message` and `set_quit_message` in a plugin.
- The panel scrolls with the mouse wheel, a bar that can be dragged, PgUp, PgDn, Home and End, and works in windows as small as 30 by 6.
- Combat of each world: knockback by kind of hit, fishing rod, mace, wind charge, ender pearl, lava and water as in the original game.
- The sounds of the original game, each one told who makes it.
- Plugins: read the hits, the places and the blocks of everybody in one request; open maps ahead (`World::prepare`); show an entity to one person (`show_entities`); close forms (`close_forms`, `close_windows`); hear only the steps and the places they need (`watch_moves`, `ignore_in`); ask all the permissions of a player at once (`permissions`).
- `crawling=off`, shortcuts of the chat, `max-commands-per-sec`.

### Lighter

- Who joins, explosions and plugins' events have a ceiling in each tick. With 30 people coming and going without a stop, the worst tick went from 1.2 s to 47 ms.
- A plugin is no longer told of events it does not use.
- 300 bots in one lobby with 17 plugins: from 25.5 to 11.1 ms a tick.

### Fixed

- Players did not see their own wings, hats and capes (F5): the game wants the identifier worked out from the Xbox account.
- The reason of a kick or a ban did not show; now it does, clean of colour codes.
- With `daylight_cycle` off, the sun still moved on the screen, and whoever joined saw the sunrise.
- A menu left open covered the match that started.
- On slow disks, and on Windows, a backup made while the database tidied itself could fail.
- Vanished staff showed up in `/list`, in the pause menu, for an instant to whoever joined, and in the message when they left.
- `/gm`, `/teleport`, `/mv` and `/unban` refused who had the permission.
- After a drink the first click of the next one was ignored; honey and suspicious stew can be taken with a full stomach.

### Safety

- Packets of who was already kicked for flooding are no longer read.
- A command with a line break could write a false line in the log.
- A broken client could fill the log with the same warning.

## 0.1.0 (December 2026)

The base: network, worlds, plugins, mods, anti-cheat, permissions, panel and `/timings`. It was never published as files.
