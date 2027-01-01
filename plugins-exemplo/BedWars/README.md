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

`plugin_data/BedWars/config.json`: `min_players`, `countdown`, `lobby_items`, `idle` (quem mexeu em algo nestes últimos segundos cai direto na próxima partida quando a dele acaba; os outros voltam ao lobby; padrão 30, e 0 manda todos ao lobby), `rules` (regras de mundo, como `kb_horizontal`) e
`board` (placar: `title`, `footer`, `bed` e `no_bed` para os sinais da cama, `utc_offset` da data). `menu_command`: comando que roda no lugar do menu de baú dos modos e mapas, para quem tem uma tela própria (o pedido
`rooms` dá as arenas e o que acontece em cada uma). `board.plugin` passa o placar para outro plugin, que recebe o pedido `show` com os valores (times, próximo evento, abates) e responde 0 para deixar o daqui. `icons` troca o item de cada botão da barra (`play`, `stats`, `team`, `leave`, `watch`, `again`, `quit`), por exemplo `{"leave": "meumod:porta"}`.

## Comandos

Quem cai do servidor com a cama de pé tem 60 segundos para voltar à partida; sem cama, ou com `/bw sair`, está fora.

`/bw jogar [modo] [mapa]`, `/bw sair`, `/bw stats`. Operadores: `/bwadmin iniciar` (sozinho vira treino), `/bwadmin tempo <segundo>`, `/bwadmin loja [melhorias]`.

## Testar

`tools/run_bedwars.sh` faz dois bots jogarem uma partida inteira.

## Dentro de um servidor com vários modos

Com `"core": "Plugin"` no `config.json`, o BedWars pergunta a esse plugin (com `call_plugin`) o que é do servidor inteiro. Nada disso é obrigatório; sem resposta, ele segue sozinho.

- `party` (`{player}`) devolve `{leader, members}`: o líder leva todos para a mesma partida e o mesmo time.
- `display` (`{player}`) devolve `{name}`: o nome que os outros veem.
- `chat` (`{player, message}`) devolve `{name, text}`, ou null para a mensagem não sair (silenciado).
- `cage` (`{player}`) devolve o bloco da jaula dele (`"minecraft:ice"`), um modelo de mod (`"entity:my:ship"`), uma casinha de sete blocos (`"design:piso,pilar,parede,vidraça,laje,escada,teto"`), ou null para o vidro do time.

E avisa a todos (com `emit`): `enter` e `lobby` quando alguém entra e sai, `played`, `kill`, `death`, `win` e `stat` (`{game: "bedwars", player, stat}`), e `metric` (`{game, player, metric}`) para missões. Para efeitos: `slain` (`{player, victim, world, pos, last}`) e `bed_broken` (`{player, world, pos}`).
