# Occator

**English** · [Português](#português) · 📖 [Documentation](https://rede-ceresmc.github.io/Occator/en/)

A **Minecraft: Bedrock Edition** server written in **Rust**: a fast base where plugins decide how the game works. Made by the CeresMC Network.

**Status:** in development. Whole game modes already run on plugins alone: BedWars, Practice and Rankup are in [`plugins-exemplo/`](plugins-exemplo). Vanilla survival (`survival=on`) is incomplete and off by default.

| | |
|---|---|
| Minecraft version | Bedrock 1.26.70, 1.26.60 and 1.26.50 (protocols 2259, 2225 and 2193) |
| Transports | RakNet (UDP) and NetherNet (WebRTC), on the same port |
| Worlds | Vanilla LevelDB, several worlds loaded at once |
| License | [GPL-3.0](LICENSE) |

## About the name

**Occator** (pronounced *oh-KAY-tor*) is a crater about 92 km wide on the dwarf planet **Ceres**, the largest object in the asteroid belt between Mars and Jupiter. It holds **Cerealia Facula**, the brightest spot on Ceres: salt left behind by brine that rose from beneath the surface. NASA's Dawn probe photographed it from 2015 on, and it became the best-known image of the planet.

In Roman mythology, Occator was the god of harrowing, one of the helpers of Ceres, goddess of the harvest. Every crater on Ceres is named after a harvest deity.

The network is **CeresMC**, and **Occator** is the software that runs it: the bright spot at the heart of Ceres.

## What already works

- Shows up in the server list (RakNet and NetherNet, with a persistent identity in `nethernet.key`).
- Full login up to spawn on both transports, with flood protection, bans and whitelist.
- Reads vanilla worlds (LevelDB) with block entities (`0x31`: signs etc.) and sends the chunks; each compressed chunk is cached and shared between players.
- Several worlds loaded from `worlds/`, automatic or on-demand creation of flat and void worlds (`/world create`), day/night cycle, weather and `level.dat` saving.
- Full multiplayer: player list with skins (and in-game skin changes), arm swing, sneaking/sprinting/swimming/gliding, emotes, `[OP]` nametag, held item (`MobEquipment`) and armour (`MobArmorEquipment`).
- Blocks: breaking and placing with orientation (stairs, logs, slabs, double slabs, furnaces/chests, trapdoors, torches, editable signs), replaceable blocks, interaction (doors/trapdoors/gates/levers), collision with players, particles/sounds, middle click (`BlockPickRequest`) and saving to LevelDB.
- Real inventory and item entities: IDs, meta, NBT, max stack size, survival rules, armour and offhand, persistence in `players/`, dropping items (`Q` or dragging) with physics, stack merging and automatic pickup.
- Health, damage and PvP: melee combat with weapon damage, armour reduction, critical hits, knockback, fall/void damage, natural regeneration, death and respawn.
- Commands with autocompletion and selectors (`@s`, `@p`, `@a`, `@r`): `/help`, `/list`, `/worlds`, `/tps`, `/say`, `/gamemode`, `/tp`, `/give`, `/clear`, `/kill`, `/world`, `/time`, `/weather`, `/difficulty`, `/setworldspawn`, `/spawnpoint`, `/gamerule`, `/title`, `/toast`, `/transfer`, `/kick`, `/ban`, `/pardon`, `/banlist`, `/whitelist`, `/save-all`, `/stop`, `/op`, `/deop`.
- Mobs: every mob in the vanilla behavior pack (`data/behavior/`), with AI read from their own entity files: components, groups, events, filters and the `minecraft:behavior.*` goals by priority; A* pathfinding, melee and ranged combat, explosions, breeding, babies, taming, loot tables, natural spawning from the spawn rules (`spawn-animals`, `spawn-monsters`, `mob-griefing`) and `/summon <entity> [x y z] [event]`. Extra packs in `behavior_packs/` replace or add entities.
- Plugins in Rust compiled to WebAssembly (`plugins/`, `/reload`): commands, events that can be cancelled or changed, menus with no chest in the world, forms, NPCs, worlds and rules per world, inventories, MySQL, HTTP and talking to other plugins. See the [plugin documentation](https://rede-ceresmc.github.io/Occator/en/getting-started.html).
- Mods: new items, blocks and mobs from a JSON file and your textures in `mods/` (see `mods-exemplo/Rubi`); the resource pack is built and sent by the server.
- Built-in anti-cheat (movement, reach, aura, timer...) that takes lag into account; plugins get an event and decide the punishment.
- Resource packs: put `.zip`/`.mcpack` files or folders with a `manifest.json` in `resource_packs/`; players download them on join (required with `force-resource-packs=on`).
- Ctrl+C, `/stop` or a plain `kill` (systemd, Docker) save worlds, `level.dat` and players before shutting down.

## Build and run

Requires Rust 1.85+ (edition 2024).

```sh
cargo build --release
cp server.properties.example server.properties
mkdir worlds            # put world folders with level.dat + db/ here
./target/release/occator
```

The server looks for `data/`, `worlds/` and `server.properties` in the folder it runs from.
`CERES_DEBUG=1` turns on detailed network logs.

Bot tests, without opening the game. They start a separate server (port 19140, a copy of the world) and don't disturb anyone playing:

```sh
bash tools/run_tests.sh
```

## Layout

```
crates/
  ceres-codec/      binary buffers, varints and NBT (BE / LE / network)
  ceres-protocol/   Bedrock packets and batch codec
  ceres-net/        transports: RakNet and NetherNet (WebRTC + HTTP signalling)
  ceres-world/      vanilla data (blocks, items, biomes) and LevelDB worlds
  ceres-plugin/     plugin API (Rust compiled to WebAssembly)
  ceres-server/     `occator` binary: sessions, login, chunk sending
data/               vanilla data from bedrock-data (CC0)
docs/               architecture, roadmap and references
site/               documentation website (GitHub Pages)
tools/              test tools
```

The internal crates keep the `ceres-` prefix. Details in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

## References

The packet format and many decisions come from other open-source servers. See [docs/REFERENCES.md](docs/REFERENCES.md).

## License

[GNU GPL v3.0](LICENSE). The files in `data/` come from [bedrock-data](https://github.com/pmmp/BedrockData) and are CC0.

---

## Português

[English](#occator) · **Português** · 📖 [Documentação](https://rede-ceresmc.github.io/Occator/pt/)

Servidor de **Minecraft: Bedrock Edition** escrito em **Rust**: uma base rápida em que os plugins decidem como o jogo funciona. Feito pela Rede CeresMC.

**Estado:** em desenvolvimento. Modos inteiros já funcionam só com plugins: BedWars, Practice e Rankup estão em [`plugins-exemplo/`](plugins-exemplo). O survival vanilla (`survival=on`) está incompleto e vem desligado.

| | |
|---|---|
| Versão do Minecraft | Bedrock 1.26.70, 1.26.60 e 1.26.50 (protocolos 2259, 2225 e 2193) |
| Transportes | RakNet (UDP) e NetherNet (WebRTC), na mesma porta |
| Mundos | LevelDB vanilla, vários mundos carregados ao mesmo tempo |
| Licença | [GPL-3.0](LICENSE) |

### Sobre o nome

**Occator** (pronuncia-se *o-CA-tor*) é uma cratera de cerca de 92 km de diâmetro no planeta anão **Ceres**, o maior objeto do cinturão de asteroides entre Marte e Júpiter. Dentro dela fica a **Cerealia Facula**, o ponto mais brilhante de Ceres: sal deixado por uma salmoura que subiu de baixo da superfície. A sonda Dawn, da NASA, fotografou a cratera a partir de 2015, e ela virou a imagem mais conhecida do planeta.

Na mitologia romana, Occator era o deus da gradagem da terra, um dos ajudantes de Ceres, a deusa da colheita. Todas as crateras de Ceres têm nomes de divindades da colheita.

A rede é a **CeresMC**, e o **Occator** é o software que faz ela funcionar: o ponto brilhante no coração de Ceres.

### O que já funciona

- Aparece na lista de servidores (RakNet e NetherNet, com identidade persistente em `nethernet.key`).
- Login completo até o spawn, pelos dois transportes, com proteção contra flood, bans e whitelist.
- Lê mundos vanilla (LevelDB) com block entities (`0x31`: placas etc.) e envia os chunks; o chunk já comprimido fica em cache e é compartilhado entre jogadores.
- Vários mundos carregados a partir de `worlds/`, criação automática/dinâmica de mundos planos e void (`/world create`), ciclo dia/noite, clima e salvamento de `level.dat`.
- Multiplayer completo: lista de jogadores com skin (e troca de skin em jogo), animações de braço, agachar/correr/nadar/planar, emotes, nametag `[OP]`, item na mão (`MobEquipment`) e armadura (`MobArmorEquipment`).
- Blocos: quebrar e colocar com orientação (escadas, troncos, lajes, lajes duplas, fornalhas/baús, alçapões, tochas, placas editáveis), blocos substituíveis, interação (portas/alçapões/portões/alavancas), colisão com jogadores, partículas/sons, botão do meio (`BlockPickRequest`) e salvamento no LevelDB.
- Inventário real e entidades de item: IDs, meta, NBT, pilha máxima, regras de sobrevivência, armadura e mão secundária, persistência em `players/`, largar itens (`Q` ou arrastar) com física, fusão de pilhas e coleta automática.
- Vida, dano e PvP: combate corpo a corpo com dano por arma, redução de armadura, crítico, knockback, dano de queda/vazio, regeneração natural, morte e respawn.
- Comandos com autocompletar e seletores (`@s`, `@p`, `@a`, `@r`): `/help`, `/list`, `/worlds`, `/tps`, `/say`, `/gamemode`, `/tp`, `/give`, `/clear`, `/kill`, `/world`, `/time`, `/weather`, `/difficulty`, `/setworldspawn`, `/spawnpoint`, `/gamerule`, `/title`, `/toast`, `/transfer`, `/kick`, `/ban`, `/pardon`, `/banlist`, `/whitelist`, `/save-all`, `/stop`, `/op`, `/deop`.
- Mobs: todos os do behavior pack vanilla (`data/behavior/`), com a IA lida dos próprios arquivos de entidade: componentes, grupos, eventos, filtros e os goals `minecraft:behavior.*` por prioridade; pathfinding A*, combate corpo a corpo e à distância, explosões, criação, filhotes, domar, loot tables, spawn natural pelas spawn rules (`spawn-animals`, `spawn-monsters`, `mob-griefing`) e `/summon <entidade> [x y z] [evento]`. Packs extras em `behavior_packs/` substituem ou adicionam entidades.
- Plugins em Rust compilado para WebAssembly (`plugins/`, `/reload`): comandos, eventos que podem ser cancelados ou alterados, menus sem baú no mundo, formulários, NPCs, mundos e regras por mundo, inventários, MySQL, HTTP e conversa entre plugins. Veja a [documentação de plugins](https://rede-ceresmc.github.io/Occator/pt/getting-started.html).
- Mods: itens, blocos e mobs novos com um arquivo JSON e as suas texturas em `mods/` (veja `mods-exemplo/Rubi`); o servidor monta e manda o pacote de texturas.
- Anti-cheat próprio (movimento, alcance, aura, timer...) que leva o lag em conta; os plugins recebem um evento e decidem a punição.
- Pacotes de textura (resource packs): coloque `.zip`/`.mcpack` ou pastas com `manifest.json` em `resource_packs/`; os jogadores baixam ao entrar (obrigatório com `force-resource-packs=on`).
- Ctrl+C, `/stop` ou um `kill` comum (systemd, Docker) salvam mundos, `level.dat` e jogadores antes de desligar.

### Compilar e rodar

Requer Rust 1.85+ (edition 2024).

```sh
cargo build --release
cp server.properties.example server.properties
mkdir worlds            # coloque aqui pastas de mundo com level.dat + db/
./target/release/occator
```

O servidor procura `data/`, `worlds/` e `server.properties` na pasta onde é executado.
`CERES_DEBUG=1` liga logs detalhados de rede.

Testes com bots, sem abrir o jogo. Eles sobem um servidor separado (porta 19140, cópia do mundo) e não atrapalham quem está jogando:

```sh
bash tools/run_tests.sh
```

### Estrutura

```
crates/
  ceres-codec/      buffers binários, varints e NBT (BE / LE / rede)
  ceres-protocol/   pacotes do Bedrock e codec de batch
  ceres-net/        transportes: RakNet e NetherNet (WebRTC + sinalização HTTP)
  ceres-world/      dados vanilla (blocos, itens, biomas) e mundos LevelDB
  ceres-plugin/     API de plugins (Rust compilado para WebAssembly)
  ceres-server/     binário `occator`: sessões, login, envio de chunks
data/               dados vanilla do bedrock-data (CC0)
docs/               arquitetura, roadmap e referências
site/               site da documentação (GitHub Pages)
tools/              ferramentas de teste
```

Os crates internos mantêm o prefixo `ceres-`. Detalhes em [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

### Referências

O formato dos pacotes e várias decisões vêm de outros servidores open source. Veja [docs/REFERENCES.md](docs/REFERENCES.md).

### Licença

[GNU GPL v3.0](LICENSE). Os arquivos em `data/` vêm do [bedrock-data](https://github.com/pmmp/BedrockData) e são CC0.
