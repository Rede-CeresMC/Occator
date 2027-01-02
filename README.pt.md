![Occator: servidor de Minecraft: Bedrock Edition em Rust, em que os plugins decidem o jogo](site/assets/banner.jpg)

[![Build](https://github.com/Rede-CeresMC/Occator/actions/workflows/build.yml/badge.svg)](https://github.com/Rede-CeresMC/Occator/actions/workflows/build.yml)
[![Docs](https://github.com/Rede-CeresMC/Occator/actions/workflows/pages.yml/badge.svg)](https://rede-ceresmc.github.io/Occator/)
[![Release](https://img.shields.io/github/v/release/Rede-CeresMC/Occator?color=6fb8ff&label=release)](https://github.com/Rede-CeresMC/Occator/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/Rede-CeresMC/Occator/total?color=6fb8ff)](https://github.com/Rede-CeresMC/Occator/releases)
![Minecraft](https://img.shields.io/badge/Bedrock-1.26.50%20%E2%80%93%201.26.70-3c8527)
![Rust](https://img.shields.io/badge/Rust-1.85%2B-b7410e)
[![License](https://img.shields.io/badge/license-GPL--3.0-blue)](LICENSE)

[English](README.md) · **Português** · [Site](https://rede-ceresmc.github.io/Occator/pt/index.html) · [Documentação](https://rede-ceresmc.github.io/Occator/pt/docs.html) · [Plugins](https://rede-ceresmc.github.io/Occator/pt/plugins.html) · [Baixar](https://rede-ceresmc.github.io/Occator/pt/download.html)

O Occator é um servidor de **Minecraft: Bedrock Edition** escrito do zero em Rust. Ele é uma base: cuida da rede, dos mundos, do combate e dos trapaceiros, e **os plugins decidem como o jogo funciona**. Modos de jogo inteiros já rodam nele só com plugins.

> **Em que pé está:** versão 0.2. Bots testaram cada comando, menu e permissão de dois servidores completos feitos com ele, e as telas principais foram vistas no Minecraft original. Ainda falta um teste longo com muitos jogadores de verdade, e o survival vanilla está incompleto e vem desligado. Experimente e crie plugins; ainda não mude para ele um servidor de que outras pessoas dependem. [O que falta](https://rede-ceresmc.github.io/Occator/pt/roadmap.html).

## Conteúdo

[Começar](#começar) · [O que ele faz](#o-que-ele-faz) · [Desempenho](#desempenho) · [Plugins](#plugins) · [Configurações](#configurações) · [Compatibilidade](#compatibilidade) · [Compilar](#compilar) · [Testes](#testes) · [Organização](#organização) · [Contribuir](#contribuir) · [Sobre o nome](#sobre-o-nome)

## Começar

**Linux** (x86-64, Ubuntu 22.04, Debian 12 ou mais novos):

```sh
mkdir occator && cd occator
curl -L https://github.com/Rede-CeresMC/Occator/releases/latest/download/occator-linux-x64.tar.gz | tar xz
./occator
```

**Windows** (10 ou 11, 64 bits): baixe o [occator-windows-x64.zip](https://github.com/Rede-CeresMC/Occator/releases/latest/download/occator-windows-x64.zip), extraia numa pasta vazia e abra o `occator.exe`. O programa não é assinado, então o Windows pode mostrar um aviso.

Ele pergunta nome, porta e mundo, e abre num [painel no terminal](https://rede-ceresmc.github.io/Occator/pt/console.html). Não precisa instalar mais nada. No jogo, adicione um servidor com o endereço e a porta que ele mostra.

![O painel: mensagens à esquerda; tempo do tick, jogadores e mundos à direita](site/assets/console-pt.png)

## O que ele faz

| | |
|---|---|
| **Plugins que não derrubam o servidor** | Rust compilado para WebAssembly, cada um na sua caixa. O que falha ou nunca termina é desligado e todos continuam jogando. O `/reload` troca o código sem reiniciar. [Guia](https://rede-ceresmc.github.io/Occator/pt/getting-started.html) |
| **Anti-cheat que entende lag** | Movimento, combate, blocos e pacotes. Antes de julgar um golpe, ele refaz o que quem bateu tinha na tela, então conexão ruim não vira acusação. [O que é verificado](https://rede-ceresmc.github.io/Occator/pt/anticheat.html) |
| **Mods** | Itens, blocos e mobs novos com um arquivo JSON e as suas texturas. O servidor monta o pacote e manda. [Guia](https://rede-ceresmc.github.io/Occator/pt/mods.html) |
| **Mundos** | LevelDB vanilla, quantos quiser ao mesmo tempo. Abra, crie, copie, resete e feche com gente jogando; uma pasta solta em `worlds/` não pede reinício. Mapas de versões antigas são convertidos. |
| **Menus e formulários** | Menus de baú sem baú no mundo, listas de botões, campos, placares, barras de chefe, NPCs com qualquer skin, textos flutuantes. |
| **Três versões ao mesmo tempo** | Jogadores na 1.26.70, 1.26.60 e 1.26.50 no mesmo mundo, por RakNet ou NetherNet, na mesma porta. |
| **Segurança** | Contas Xbox conferidas com as chaves da Microsoft, criptografia, limites de pacotes, comandos e logins. Pode ficar atrás de um proxy como o WaterdogPE. |
| **Administração** | Permissões com grupos, ban por nome e endereço, whitelist, backup por horário, `/tps` e `/timings`, um relatório de onde vai o tempo de um tick, plugin por plugin. |

## Desempenho

| Jogadores (bots) | Ticks por segundo | Trabalho de um tick (de 50 ms) | Processador | Memória |
|---|---|---|---|---|
| 1.000, sem plugins | 20,0 | 14,1 ms | 1,6 núcleo | 692 MB |
| 2.500, sem plugins | 20,0 | 37,4 ms | 3,3 núcleos | 1,2 GB |
| 300 num lobby só, 17 plugins | 20,0 | 11,1 ms | | 374 MB |
| 600 num lobby só, 17 plugins | 20,0 | 24,3 ms | | 490 MB |

Bots que andam, lutam, constroem, conversam, entram e saem, com o ping e as perdas de conexões reais, num Ryzen 5 5500 que também roda os bots. **Não são jogadores de verdade**: use os números para comparar versões e meça o seu servidor. Nenhum servidor pode prometer 20 ticks por segundo com qualquer plugin; este diz qual é o plugin lento.

[Como é medido](https://rede-ceresmc.github.io/Occator/pt/performance.html) · [Como deixar o servidor e os plugins leves, passo a passo](docs/OTIMIZACAO.md)

## Plugins

```rust
use ceres_plugin::*;

#[derive(Default)]
struct Loja;

impl Plugin for Loja {
    fn on_enable(&mut self) {
        register_command("loja", "Abre a loja");
    }

    fn on_command(&mut self, player: &Player, _command: &str, _args: &[String]) {
        let mut menu = Menu::new("loja", "§6Loja", MenuSize::Chest);
        menu.set(13, Item::new("minecraft:diamond").name("§bDiamante").lore(&["§7Clique para pegar um"]));
        player.open_menu(&menu);
    }

    fn on_menu_click(&mut self, player: &Player, menu: &str, slot: u32) {
        if (menu, slot) == ("loja", 13) {
            player.give(&Item::new("minecraft:diamond"));
            player.close_menu();
        }
    }
}

ceres_plugin::plugin!(Loja);
```

Solte a pasta em `plugins/` e ligue o servidor: ele compila e carrega sozinho. Um servidor que só usa plugins prontos não precisa do Rust.

- **Pegar um:** a [página de plugins](https://rede-ceresmc.github.io/Occator/pt/plugins.html) mostra o que as pessoas fizeram, direto do GitHub.
- **Fazer um:** comece pelo [Occator-Plugin-Base](https://github.com/Rede-CeresMC/Occator-Plugin-Base), que já compila e monta o download.
- **Publicar:** um repositório público com o tópico `occator-plugin` aparece sozinho. [O que ele precisa ter](https://rede-ceresmc.github.io/Occator/pt/publish.html).
- **Aprender com um grande:** [BedWars, Practice, Rankup e um lobby](plugins-exemplo) estão neste repositório.

A API inteira: [documentação](https://rede-ceresmc.github.io/Occator/pt/docs.html) e [rustdoc](https://rede-ceresmc.github.io/Occator/rustdoc/ceres_plugin/index.html).

## Configurações

Tudo fica na pasta onde ele roda.

| | |
|---|---|
| `server.properties` | porta, distâncias, limites, mensagens. [Todas as opções](https://rede-ceresmc.github.io/Occator/pt/server.html) |
| `permissions.json`, `ops.txt` | quem pode o quê. [Comandos](https://rede-ceresmc.github.io/Occator/pt/commands.html) |
| `worlds/`, `plugins/`, `mods/`, `resource_packs/` | o que o servidor carrega |
| `plugin_data/` | configurações e dados de cada plugin |
| `backups/` | cópias dos mundos e dos jogadores, por horário |

`stop`, Ctrl+C e um `kill` comum salvam tudo antes de fechar.

## Compatibilidade

| | |
|---|---|
| Minecraft | Bedrock 1.26.70, 1.26.60 e 1.26.50 (protocolos 2259, 2225 e 2193): celular, console, Windows |
| Sistema | Linux x86-64 (recomendado) e Windows 10/11, 64 bits |
| Mundos | Bedrock vanilla (LevelDB) |
| Plugins | Rust, por WebAssembly. Plugins do PocketMine, PowerNukkitX e outros não rodam aqui |
| Survival vanilla | `survival=on`, incompleto: só para testes |

## Compilar

Rust 1.85 ou mais novo. O resultado é um arquivo só:

```sh
git clone https://github.com/Rede-CeresMC/Occator
cd Occator
cargo build --release
./target/release/occator
```

## Testes

Bots que falam o protocolo do jogo, em servidores só deles, que não atrapalham quem está jogando:

```sh
cargo test                          # as partes
bash tools/run_tests_parallel.sh    # tudo o que o jogo faz
bash tools/run_anticheat.sh         # jogadores honestos com lag, e trapaceiros
bash tools/run_crowd.sh 500 30      # 500 jogadores por 30 segundos
```

## Organização

```
crates/
  ceres-codec/      buffers binários, varints e NBT
  ceres-protocol/   pacotes do Bedrock, de cada versão
  ceres-net/        RakNet e NetherNet (WebRTC)
  ceres-world/      dados vanilla e mundos LevelDB
  ceres-worldgen/   geração de mundo
  ceres-plugin/     a API de plugins
  ceres-server/     o programa `occator`: o jogo, as regras, o anti-cheat, o painel
plugins-exemplo/    servidores inteiros feitos com plugins
mods-exemplo/       um mod para copiar
data/               dados vanilla do bedrock-data (CC0)
docs/               arquitetura, otimização, roadmap, referências
site/               o site e a página de plugins
tools/              os bots
```

[Arquitetura](docs/ARCHITECTURE.md) · [Referências](docs/REFERENCES.md): o formato dos pacotes e várias decisões vêm de outros servidores open source.

## Contribuir

Achou um problema ou tem uma ideia? [Abra uma issue](https://github.com/Rede-CeresMC/Occator/issues). Para mudar o código, leia antes o [CONTRIBUTING.md](CONTRIBUTING.md). Um jeito de derrubar o servidor ou burlar uma permissão vai em particular: [SECURITY.md](SECURITY.md). O que mudou em cada versão: [CHANGELOG.md](CHANGELOG.md).

## Sobre o nome

**Occator** (*o-CA-tor*) é uma cratera de 92 km no planeta anão **Ceres**, e dentro dela fica o ponto mais brilhante daquele mundo: sal deixado por uma salmoura que subiu de baixo. Na mitologia romana, era o deus da gradagem da terra, ajudante de Ceres, a deusa da colheita. A rede que faz este servidor é a **CeresMC**; o Occator é o ponto brilhante dela.

## Licença

[GPL-3.0](LICENSE). Os arquivos em `data/` vêm do [bedrock-data](https://github.com/pmmp/BedrockData) e são CC0, menos `data/worldgen/java_blocks.json.gz`, feito a partir dos mapeamentos do [Geyser](https://github.com/GeyserMC/mappings) (MIT) e do [Pumpkin](https://github.com/Pumpkin-MC/Pumpkin) (GPL-3.0). Os plugins são compilados com a API de plugins, que também é GPL-3.0: um que você distribuir precisa de uma licença compatível.

Não é um produto oficial do Minecraft. Não é aprovado pela Mojang ou pela Microsoft, nem ligado a elas.
