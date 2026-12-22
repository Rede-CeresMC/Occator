# BedWars

Um BedWars completo feito só com a API de plugins do Occator (nada no servidor é especial para ele).

- Filas por modo (solo, duplas, squad), escolha de mapa, gaiolas, contagem.
- Forjas, geradores de diamante e esmeralda que melhoram com o tempo, morte súbita.
- Loja de itens e de melhorias em menu de 27 espaços, 7 melhorias, 4 armadilhas.
- Itens especiais: bola de fogo, TNT, ovo ponte, estilingue, phantom, checkpoint, plataforma de impulso, leite mágico, poções, rastreador.
- Camas, abates finais, espectador, placar, chat de time, estatísticas.
- O mapa nunca é alterado no disco: abre sem gravação e fecha no fim da partida.

## Instalar

1. Copie esta pasta para `plugins/BedWars` (ou só o `plugin.yml` e o `plugin.wasm` compilado).
2. Coloque os mapas em `worlds/` e, no `server.properties`, deixe só o lobby em `load-worlds` (ex.: `load-worlds=world`).
3. Descreva as arenas em `plugin_data/BedWars/arenas.json`. Um exemplo pequeno: `tools/bedwars_arena.json`.

Cada arena tem `name`, `mode` (`solo`, `dupla`, `squad`), `world`, `teams`, `generators` e `shops`. Uma posição é
`[x, y, z, yaw, pitch]`. Opcionais: `build_max_y`, `radius` (limite, 150), `center` (`[x, z]`) e `void_y`.

`plugin_data/BedWars/config.json`: `min_players`, `countdown`, `lobby_items` e `rules` (regras de mundo, como `kb_horizontal`).

## Comandos

Quem cai do servidor com a cama de pé tem 60 segundos para voltar à partida; sem cama, ou com `/bw sair`, está fora.

`/bw jogar [modo] [mapa]`, `/bw sair`, `/bw stats`. Operadores: `/bwadmin iniciar` (sozinho vira treino), `/bwadmin tempo <segundo>`, `/bwadmin loja [melhorias]`.

## Testar

`tools/run_bedwars.sh` faz dois bots jogarem uma partida inteira.
