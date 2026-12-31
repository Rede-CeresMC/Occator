# Lobby

O lobby de uma rede de modos: um NPC por modo, impulso, rankings flutuantes, bússola e placar. Tudo vem de
`plugin_data/Lobby/config.json`; os números vêm dos plugins dos modos.

```json
{
  "world": "Lobby", "spawn": [0.5, 73, 52.5, 180], "time": 1000, "void_y": 0,
  "board": {"title": "§l§aMEU SERVIDOR", "lines": ["§fTag§7: {group}", "§fOnline§7: §b{online}", "§6Coins§7: §6{coins}", "§eexemplo.com"],
            "defaults": {"group": "§fGuest", "coins": 0}},
  "npcs": [{"title": "§l§bBED WARS", "subtitle": "§eJogando: {online}", "png": "npc.png", "pos": [-5.5, 68, -6.5], "yaw": 0,
            "scale": 1.5, "mode": "BedWars", "command": "bw jogar"}],
  "tops": [{"title": "§lTop Abates", "mode": "BedWars", "stat": "kills", "lines": 10, "pos": [-9.5, 70, 23.5]}],
  "pads": [{"from": [-3, 73, 48], "to": [3, 73, 49], "forward": 3.5, "up": 0.8}]
}
```

- NPC: `png` é a skin (em `plugin_data/Lobby/`). Para um modelo próprio, use `"type": "rede:npc"`, uma entidade de um mod (`mods/`):
  o jogo não aceita modelo próprio em skin. Com `"plate": true`, o nome fica por conta do modelo, que lê quantos estão jogando em
  `query.mark_variant` (-1: em breve). Sem `command`, mostra `message`.
- `mode` é o nome do plugin do modo. Ele responde em `on_request`: `online` (número) e `top` (`{"stat", "count"}` → `[[nome, valor]]`).
  Sem o plugin, aparece "Em breve".
- Ao devolver alguém ao lobby, o modo avisa com `emit("lobby", json!({"player": nome}))`, e o Lobby entrega a bússola e o placar.
- Placar: `{online}`, `{online:BedWars}`, `{ping}`, `{player}`; o resto vem de `players.json` (`{"Nome": {"coins": 10}}`) ou de `defaults`. Com `"core": "Plugin"`, vem do pedido `profile` (`{"player"}`) a esse plugin, que guarda os jogadores do servidor inteiro.
- `board.plugin`: outro plugin que desenha o placar no lugar deste. Ele recebe o pedido `show` com `{player, mode, place, values}` e responde 0 para deixar o daqui.
- `play_item` é o item de escolher o jogo (padrão `minecraft:compass`; vale um item de mod).
- `items` põe mais itens na barra, cada um com um comando: `[{"slot": 6, "id": "minecraft:chest", "name": "§dCosméticos", "command": "cosmeticos"}]`.
- `spawn` é `[x, y, z, yaw]`; quem passa abaixo de `void_y` volta para ele.
- `/lobby` (`/hub`, `/l`, `/spawn`) traz de volta. Quem está numa partida sai por ela: `"leave": {"BedWars": "bw sair"}` diz o comando de
  cada modo, e o plugin em `core` responde ao pedido `playing` (`{"player"}`) com o nome do modo.
- `/lobby editar` (permissão `lobby.admin`) põe, muda, traz, vira e remove personagens, textos, rankings e estátuas de dentro do jogo, e
  marca o ponto de entrada. Tudo fica onde o administrador está, olhando para onde ele olha, e é gravado no `config.json`.
- `texts`: `[{"text": "§eBem-vindo!", "pos": [0, 70, 0]}]`. `statues` mostra em pessoa quem está numa colocação:
  `[{"mode": "BedWars", "stat": "wins", "rank": 1, "label": "vitórias", "pos": [4, 69, 10], "yaw": 180, "scale": 1.5}]`.
- NPC sem `type` nem `png` usa a skin guardada em `skin` (o editor guarda a de quem o criou).
- No BedWars, use `"lobby_items": false` no `config.json`.

Teste: `tools/run_lobby.sh <pasta do servidor>`.
- `play_command`: o comando que a bússola roda, se outro plugin desenha o menu de jogos (sem ele, abre a lista dos NPCs).
