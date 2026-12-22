# Practice

Servidor de practice feito só com a API de plugins do Occator.

- **FFA** por modo, com kit, proteção de entrada, marca de combate, sequência de abates.
- **Duelos** pela fila (junta os ELOs mais próximos) ou por desafio, vários ao mesmo tempo no mesmo mundo.
- Modos prontos: NoDebuff, Gapple, Sopa, Boxe (ganha quem acerta 100 golpes) e Sumo (perde quem cai).
- Sair no meio da luta conta como derrota. Em combate no FFA nenhum comando funciona.
- Placar, vida e ping embaixo do nome, perfil e ranking.
- Mundos e arenas feitos pelo plugin, nunca gravados no disco.

## Instalar

Copie esta pasta para `plugins/Practice`. Não precisa de mapa nem de configuração.

## Modos

`plugin_data/Practice/modes.json` nasce com os modos acima e aceita outros:

| campo | o que faz |
|---|---|
| `key`, `name`, `icon` | nome nos comandos, nome na tela e imagem do botão |
| `items`, `armor` | o kit; `"slots": 34` repete o item em 34 espaços |
| `effects` | `{"speed": 1}` |
| `ffa` | `false` = só duelo |
| `hits_to_win` | ganha quem acertar tantos golpes, sem tirar vida |
| `ring` | arena redonda, perde quem cair |
| `soup` | a sopa cura na hora |
| `rules` | regras de mundo, como `kb_horizontal`, `kb_vertical` e `hit_delay` |

## Comandos

`/ffa [modo]`, `/duelo [modo]`, `/desafiar <jogador> [modo]`, `/aceitar`, `/lobby`, `/perfil [jogador]`, `/ranking`.

## Testar

`tools/run_practice.sh` faz três bots jogarem o FFA e os duelos.
