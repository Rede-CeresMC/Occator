# BedWars

Um BedWars completo feito só com a API de plugins do Occator (nada no servidor é especial para ele).

- Filas por modo (solo, duplas, squad), escolha de mapa, gaiolas, contagem.
- Forjas, geradores de diamante e esmeralda que melhoram com o tempo, morte súbita.
- Loja de itens por categorias, com favoritos de cada jogador, e loja de upgrades com 7 melhorias e fila de 3 armadilhas.
- Bater num baú ou ender chest guarda o item da mão.
- Quem morre espera voando, invisível e sem corpo: não atravessa o mapa nem atrapalha quem está construindo.
- Itens especiais: bola de fogo, TNT, ovo ponte, estilingue, phantom, checkpoint, plataforma de impulso, leite mágico, poções, rastreador.
- Camas, abates finais, espectador, placar, chat de time, estatísticas.
- O mapa nunca é alterado no disco: abre sem gravação e fecha no fim da partida.

## Instalar

1. Copie esta pasta para `plugins/BedWars` (ou só o `plugin.yml`, o `plugin.wasm` compilado e a pasta `mod`, dos blocos que giram sobre os geradores).
2. Coloque os mapas em `worlds/` e, no `server.properties`, deixe só o lobby em `load-worlds` (ex.: `load-worlds=world`).
3. Descreva as arenas em `plugin_data/BedWars/arenas.json`. Um exemplo pequeno: `tools/bedwars_arena.json`.

Cada arena tem `name`, `mode` (`solo`, `dupla`, `squad`), `world`, `teams`, `generators` e `shops`. Uma posição é
`[x, y, z, yaw, pitch]`. Opcionais: `chests` (`[[x, y, z]]`, baús com o texto "bata para depositar"), `build_max_y`, `radius` (limite, 150), `center` (`[x, z]`) e `void_y`.

`plugin_data/BedWars/config.json`: `min_players`, `countdown`, `lobby_items`, `rules` (regras de mundo, como `kb_horizontal`) e
`board` (placar: `title`, `footer`, `bed` e `no_bed` para os sinais da cama, `utc_offset` da data).

## Comandos

Quem cai do servidor com a cama de pé tem 60 segundos para voltar à partida; sem cama, ou com `/bw sair`, está fora.

`/bw jogar [modo] [mapa]`, `/bw sair`, `/bw stats`. Operadores: `/bwadmin iniciar` (sozinho vira treino), `/bwadmin tempo <segundo>`, `/bwadmin loja [melhorias]`.

## Testar

`tools/run_bedwars.sh` faz dois bots jogarem uma partida inteira.
