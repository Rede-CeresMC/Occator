# Occator

**English** · [Português](#português) · 📖 [Documentation](https://rede-ceresmc.github.io/Occator/en/)

A **Minecraft: Bedrock Edition** server written in **Rust**: a fast base where plugins decide how the game works. Made by the CeresMC Network.

**Status:** in development. The base is ready to be tried: whole game modes run on plugins alone (BedWars, Practice, Rankup and a lobby are in [`plugins-exemplo/`](plugins-exemplo)). Before the first official release it still needs a long run with real players and its first published builds: see [status and roadmap](https://rede-ceresmc.github.io/Occator/en/roadmap.html). Vanilla survival (`survival=on`) is incomplete and off by default.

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

## What it does

- **Plugins decide the game.** Rust compiled to WebAssembly (`plugins/`, `/reload`), each one isolated: one that fails is switched off and the server goes on. Commands, events that can be cancelled or changed, menus with no chest in the world, forms, NPCs, skins, worlds and rules per world, files, MySQL, HTTP. See the [documentation](https://rede-ceresmc.github.io/Occator/en/getting-started.html).
- **Mods.** New items, blocks and mobs from a JSON file and your textures in `mods/` (see `mods-exemplo/Rubi`); the server builds and sends the resource pack.
- **Three Minecraft versions at once**, over RakNet or NetherNet, with verified Xbox accounts, encryption and flood protection. It can sit behind a proxy (`proxies=`).
- **Built-in anti-cheat** for movement, combat, blocks and packets. It rebuilds what the attacker had on the screen, so lag is not taken for cheating; plugins decide the punishment. [What is checked](https://rede-ceresmc.github.io/Occator/en/anticheat.html).
- **Worlds.** Vanilla LevelDB, several at once: open, create (flat, void, generated), copy, reset and unload while the server runs. Maps from older versions are converted.
- **Administration.** Permissions with groups, bans, whitelist, automatic backups, `/tps` and `/metrics`. `stop`, Ctrl+C and a plain `kill` save everything.
- **Multiplayer, blocks, inventories, combat, commands with autocompletion and mobs** whose AI is read from the vanilla entity files. The survival rules can be turned on for the whole server or one world.

## Performance

| Players (bots) | Ticks per second | Work of a tick (of 50 ms) | Processor | Memory |
|---|---|---|---|---|
| 1,000 | 20.0 | 17.4 ms | 1.7 cores | 707 MB |
| 2,500 (the limit of this PC) | 20.0 | 42.3 ms | 3.5 cores | 1.2 GB |

Bots that play as people do (they walk, fight, build, talk, come and go), with the ping and losses of real connections, on one Ryzen 5 5500 that also runs the bots, and without plugins. **They are not real players**: use the numbers to compare versions and measure your own server. How it works and how to run the test: [performance](https://rede-ceresmc.github.io/Occator/en/performance.html).

## Build and run

Requires Rust 1.85+ (edition 2024). The result is a single file, for Linux or Windows:

```sh
cargo build --release
./target/release/occator
```

The first time it asks for a name, a port and a world, and opens the server in a [panel on the terminal](https://rede-ceresmc.github.io/Occator/en/console.html): players, what each plugin takes of a tick, worlds, commands with completion. `--simple` opens a plain coloured console instead. Everything is kept in the folder it runs from; new worlds dropped in `worlds/` need no restart.

![The panel](site/assets/console-en.png)

`CERES_DEBUG=1` turns on detailed network logs.

Bot tests, without opening the game. They start separate servers (ports from 19140 up, with worlds of their own) and don't disturb anyone playing:

```sh
bash tools/run_tests_parallel.sh    # everything the game does
bash tools/run_anticheat.sh         # honest players with lag, and cheaters
bash tools/run_crowd.sh 500 30      # 500 players for 30 seconds
```

## Layout

```
crates/
  ceres-codec/      binary buffers, varints and NBT (BE / LE / network)
  ceres-protocol/   Bedrock packets and batch codec
  ceres-net/        transports: RakNet and NetherNet (WebRTC + HTTP signalling)
  ceres-world/      vanilla data (blocks, items, biomes) and LevelDB worlds
  ceres-worldgen/   Java Edition world generation, driven by datapacks
  ceres-plugin/     plugin API (Rust compiled to WebAssembly)
  ceres-server/     `occator` binary: the game, its rules, anti-cheat, metrics
data/               vanilla data from bedrock-data (CC0)
docs/               architecture, roadmap and references
site/               documentation website (GitHub Pages)
tools/              test tools
vendor/             rusty-leveldb 4.0.2 with one fix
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

**Estado:** em desenvolvimento. A base está pronta para ser testada: modos inteiros funcionam só com plugins (BedWars, Practice, Rankup e um lobby estão em [`plugins-exemplo/`](plugins-exemplo)). Antes do primeiro lançamento oficial ainda faltam um teste longo com jogadores de verdade e executáveis prontos: veja [situação e roadmap](https://rede-ceresmc.github.io/Occator/pt/roadmap.html). O survival vanilla (`survival=on`) está incompleto e vem desligado.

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

### O que ele faz

- **Os plugins decidem o jogo.** Rust compilado para WebAssembly (`plugins/`, `/reload`), cada um isolado: um que falha é desligado e o servidor continua. Comandos, eventos que podem ser cancelados ou alterados, menus sem baú no mundo, formulários, NPCs, skins, mundos e regras por mundo, arquivos, MySQL, HTTP. Veja a [documentação](https://rede-ceresmc.github.io/Occator/pt/getting-started.html).
- **Mods.** Itens, blocos e mobs novos com um arquivo JSON e as suas texturas em `mods/` (veja `mods-exemplo/Rubi`); o servidor monta e manda o pacote de texturas.
- **Três versões do Minecraft ao mesmo tempo**, por RakNet ou NetherNet, com contas Xbox conferidas, criptografia e proteção contra flood. Pode ficar atrás de um proxy (`proxies=`).
- **Anti-cheat próprio** de movimento, combate, blocos e pacotes. Ele refaz o que quem bateu tinha na tela, então lag não vira acusação; os plugins decidem a punição. [O que é verificado](https://rede-ceresmc.github.io/Occator/pt/anticheat.html).
- **Mundos.** LevelDB vanilla, vários ao mesmo tempo: abrir, criar (plano, vazio, gerado), copiar, resetar e descarregar com o servidor rodando. Mapas de versões antigas são convertidos.
- **Administração.** Permissões com grupos, bans, whitelist, backup automático, `/tps` e `/metrics`. `stop`, Ctrl+C e um `kill` comum salvam tudo.
- **Multiplayer, blocos, inventários, combate, comandos com autocompletar e mobs** com a IA lida dos arquivos vanilla. As regras de sobrevivência podem ser ligadas no servidor inteiro ou em um mundo.

### Desempenho

| Jogadores (bots) | Ticks por segundo | Trabalho de um tick (de 50 ms) | Processador | Memória |
|---|---|---|---|---|
| 1.000 | 20,0 | 17,4 ms | 1,7 núcleo | 707 MB |
| 2.500 (o limite deste PC) | 20,0 | 42,3 ms | 3,5 núcleos | 1,2 GB |

Bots que jogam como gente (andam, lutam, constroem, conversam, entram e saem), com o ping e as perdas de conexões reais, num Ryzen 5 5500 que também roda os bots, e sem plugins. **Não são jogadores de verdade**: use os números para comparar versões e meça o seu servidor. Como funciona e como rodar o teste: [desempenho](https://rede-ceresmc.github.io/Occator/pt/performance.html).

### Compilar e rodar

Requer Rust 1.85+ (edition 2024). O resultado é um arquivo só, para Linux ou Windows:

```sh
cargo build --release
./target/release/occator
```

Na primeira vez ele pergunta nome, porta e mundo, e abre o servidor num [painel no terminal](https://rede-ceresmc.github.io/Occator/pt/console.html): jogadores, quanto cada plugin gasta de um tick, mundos, comandos que se completam. `--simples` abre um console colorido, sem o painel. Tudo fica na pasta onde ele é executado; mundos novos soltos em `worlds/` não pedem reinício.

![O painel](site/assets/console-pt.png)

`CERES_DEBUG=1` liga logs detalhados de rede.

Testes com bots, sem abrir o jogo. Eles sobem servidores separados (portas a partir da 19140, com mundos próprios) e não atrapalham quem está jogando:

```sh
bash tools/run_tests_parallel.sh    # tudo o que o jogo faz
bash tools/run_anticheat.sh         # jogadores honestos com lag, e trapaceiros
bash tools/run_crowd.sh 500 30      # 500 jogadores por 30 segundos
```

### Estrutura

```
crates/
  ceres-codec/      buffers binários, varints e NBT (BE / LE / rede)
  ceres-protocol/   pacotes do Bedrock e codec de batch
  ceres-net/        transportes: RakNet e NetherNet (WebRTC + sinalização HTTP)
  ceres-world/      dados vanilla (blocos, itens, biomas) e mundos LevelDB
  ceres-worldgen/   geração de mundo da Java Edition, guiada por datapacks
  ceres-plugin/     API de plugins (Rust compilado para WebAssembly)
  ceres-server/     binário `occator`: o jogo, as regras, anti-cheat, métricas
data/               dados vanilla do bedrock-data (CC0)
docs/               arquitetura, roadmap e referências
site/               site da documentação (GitHub Pages)
tools/              ferramentas de teste
vendor/             rusty-leveldb 4.0.2 com uma correção
```

Os crates internos mantêm o prefixo `ceres-`. Detalhes em [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

### Referências

O formato dos pacotes e várias decisões vêm de outros servidores open source. Veja [docs/REFERENCES.md](docs/REFERENCES.md).

### Licença

[GNU GPL v3.0](LICENSE). Os arquivos em `data/` vêm do [bedrock-data](https://github.com/pmmp/BedrockData) e são CC0.
