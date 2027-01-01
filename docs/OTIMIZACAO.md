# Como deixar tudo leve

Guia para quem tem um servidor Occator ou escreve plugins para ele. Vai do que mais ajuda ao que menos ajuda, com o motivo de cada coisa. Tudo aqui saiu de servidores medidos com bots; onde há número, ele foi medido e diz como.

**O resumo em cinco linhas**

1. Meça antes de mexer: `/timings` diz qual plugin gasta, `/metrics 60` diz qual parte do servidor gasta.
2. Não receba o que não usa: `ignore_in` e `MoveWatch` cortam a maior parte do gasto de um plugin de minigame.
3. Não faça para todos o que só mudou para um.
4. Nada de varrer todos os jogadores a cada tick. Uma vez por segundo, ou só quem mudou.
5. Trabalho grande vai em pedaços, um por tick.

## O que é "20 TPS"

O servidor faz 20 rodadas (ticks) por segundo. Cada uma tem **50 ms**. Enquanto o trabalho cabe nesses 50 ms, o jogo anda a 20 TPS cravados; se passa, tudo atrasa junto para todo mundo.

Então a conta que importa não é "quantos TPS", que fica em 20 até o dia em que despenca. É **quanto sobra dos 50 ms**:

| Trabalho de um tick (95%) | O que significa |
|---|---|
| até 20 ms | folga. Aguenta um pico sem ninguém notar |
| 20 a 35 ms | bom, mas um pico grande (muita gente entrando, explosões) já aparece |
| 35 a 50 ms | no limite. Hora de dividir em dois servidores ou cortar gasto |
| mais de 50 ms | o TPS cai |

Ninguém pode prometer que o TPS **nunca** vai cair: o computador pode estar ocupado com outra coisa, o disco pode falhar, um plugin novo pode ter um erro. O que dá para fazer é ter folga, e fazer o trabalho grande esperar a vez dele em vez de parar o jogo. É o que este guia ensina.

## Passo 1: medir

| Comando | Para quê |
|---|---|
| `/tps` | os TPS contados de verdade |
| `/metrics 60` | o último minuto: meio, 95%, 99% e pior tick, e o que mais custou dentro do servidor |
| `/timings 60` | quanto **cada evento de cada plugin** gastou em 60 segundos: vezes, média e pior vez (`/timings save` grava num arquivo) |
| `server.log` | todo tick acima de 100 ms, com o que o deixou lento |

Olhe duas colunas do `/timings`: **total** (o que pesa sempre) e **pior vez** (o que dá um tranco). São problemas diferentes. O primeiro se resolve fazendo menos vezes; o segundo, dividindo em pedaços.

Sem jogadores não há o que medir. `tools/run_crowd.sh 300 30` enche um servidor com 300 bots que andam, batem, falam e constroem, e mostra o antes e o depois.

## Passo 2: o que mudar no `server.properties`

| Opção | Efeito |
|---|---|
| `view-distance=6` | a que mais pesa em memória e rede. Minigame raramente precisa de mais do que 6 a 8. `view-distance.<mundo>` muda num mundo só |
| `player-limit` | quantos jogadores cada um tem na tela. Num lobby com centenas, é o que mais ajuda o celular fraco e a rede |
| `player-distance`, `entity-distance`, `entity-limit` | o mesmo, por distância e para mobs e NPCs |
| `max-commands-per-sec`, `max-packets-per-sec` | ninguém sobrecarrega o servidor apertando sem parar |
| `survival=off` | sem as regras de sobrevivência (mobs soltos, fome, plantas). É o padrão |
| `metrics=off` | deixe desligado quando não estiver investigando |

## Passo 3: plugins

É aqui que quase sempre está o gasto. O plugin roda na mesma thread do jogo, e cada evento entregue tem um custo fixo: montar os dados, entrar no plugin, esperar a resposta. Um plugin que responde "não é comigo" mil vezes por segundo gasta quase o mesmo que um que trabalha.

### Não receba o que não usa

```rust
fn on_enable(&mut self) {
    listen(&["move", "toggle"]);
    // o que as pessoas fazem no lobby não é da conta do minigame
    ignore_in(&["Lobby"], &["toggle", "inventory", "damage", "item_use"]);
    // e os passos só interessam no trampolim e abaixo do chão
    MoveWatch::new().area("Lobby", [-3, 60, 10], [3, 64, 12]).below("Lobby", 20).set();
}
```

- Evento que o plugin não escreveu já não chega: o servidor percebe sozinho. Por isso, **não escreva um método vazio** "para depois".
- `on_move` sem `MoveWatch` chega a cada bloco que cada pessoa anda, no servidor inteiro. É o mais caro de todos.
- Num lobby de 300 pessoas com todos os plugins de uma rede de minigames, `ignore_in`, `MoveWatch` e as duas dicas seguintes levaram o tick médio de 25,5 ms para 11,1 ms, e os TPS, durante as entradas, de 13,8 para 20.

### Só quem mudou

```rust
// ruim: redesenha para os 300 quando um entra
for p in online_players() { self.draw_board(&p); }

// bom: redesenha para quem entrou, e guarda o que já mostrou
if self.shown.get(&p.name) != Some(&text) {
    p.set_scoreboard(title, &lines);
    self.shown.insert(p.name.clone(), text);
}
```

Com o primeiro jeito, 300 pessoas entrando dão 300 × 300 = 90.000 desenhos. Com o segundo, 300.

### Um pedido em vez de cem

Cada função que fala com o servidor (`has_permission`, `info`, `set_item`...) é uma ida e volta. Quando existe a versão em lote, use:

| Em vez de | Use |
|---|---|
| `has_permission` para cada item da loja | `let may = player.permissions();` e `may.has(...)` |
| `set_item` em cada lugar | `set_items(&[...])` |
| `set(json!({...}))` várias vezes | um `set` com tudo junto |
| `show` para cada entidade | `show_entities(&[...], false)` |
| `world.particle` num laço | `world.particles(&[...])` |
| `player.info()` três vezes na mesma função | uma vez, guardada numa variável |

Um menu de 40 capas fazia 307 perguntas de permissão a cada abertura e levava 8 ms. Com `permissions()` faz uma, e leva 3,7 ms.

### Relógios (tarefas)

- Um `schedule_repeating(1, 1)` roda 20 vezes por segundo. Só para o que o olho vê andar: pet, animação, veículo. Placar, conferência e contagem regressiva vivem bem com 1 vez por segundo.
- Saia cedo: `if self.games.is_empty() { return; }` na primeira linha.
- **Espalhe**: com 10 partidas, não faça o segundo de todas no mesmo tick. Dê a cada uma um tick diferente (`(now + slot) % 20 == 0`). O total é o mesmo, e o pior tick fica 10 vezes menor.
- Lista grande em fatias: 300 placares de uma vez é um tranco; 15 por tick terminam em 1 segundo e ninguém nota.

### Arquivos e banco

- Não grave a cada mudança. Marque o que mudou e grave alguns por segundo, e o resto em `on_disable`.
- Um arquivo por jogador, não um arquivo com todos: gravar um não pode custar o tamanho de todos.
- MySQL e web nunca respondem na hora: use `sql` e `HttpRequest` e continue quando `on_sql` / `on_http` chegar. O servidor não espera, e o jogo não para.
- Guarde em memória o que se lê sempre (grupo, moedas, preferências) e vá ao banco só ao entrar e ao mudar.

### Mundos

- Copiar e abrir um mapa é o que mais pesa no começo de uma partida. Deixe o próximo aberto **antes** de precisar, um por vez.
- Feche os mundos sem partida. Mundo aberto e vazio custa memória.
- Mudou muitos blocos? Mande a lista inteira num pedido só.

### Entidades

- Cada NPC, texto e item solto é mandado para todos que o veem. 15.000 itens no chão ainda cabem no tick do servidor, mas não no celular de quem está olhando: limite e limpe.
- Um texto flutuante que muda a cada segundo para 300 pessoas são 300 pacotes por segundo. Mude só quando o texto mudou.

## Passo 4: o que o servidor já faz por você

| Problema | O que ele faz |
|---|---|
| Cem pessoas entram juntas | as contas são conferidas em outra thread, e as entradas têm 15 ms de cada tick: entram em fila, e quem joga não sente |
| Centenas de TNT | 12 ms por tick; o resto explode nos ticks seguintes |
| Alguém manda milhares de pacotes | é cortado antes de chegar ao jogo |
| Salvar mundos e jogadores | vai para outra thread; o jogo não espera o disco |
| Comprimir, criptografar e enviar | em várias threads; o que muitos recebem é feito uma vez só |
| Um plugin trava ou erra | é parado e desligado; o servidor continua |

### Por que os plugins não rodam em várias threads

Porque dois plugins mexendo no mesmo jogador ao mesmo tempo dão itens duplicados e dinheiro do nada. O jogo tem uma thread só para as regras, e tudo que **não** é regra (rede, disco, contas, geração) já está fora dela. O caminho para crescer além de uma thread é o próximo passo.

## Passo 5: milhares de jogadores

Um servidor tem um teto, e ele depende dos plugins e do que as pessoas fazem. Passou de 35 ms por tick em horário cheio? Não adianta espremer mais: **divida**.

```
                    ┌── lobby 1, lobby 2
jogadores ── proxy ─┼── minigames 1, minigames 2, minigames 3
                    └── practice
```

- Cada servidor é um processo, com o seu núcleo de processador. Três de 300 pessoas ficam leves onde um de 900 ficaria no limite.
- Se um cai, os outros continuam.
- O que é de todos (moedas, cargos, amigos, punições) fica num banco de dados, e cada servidor guarda em memória só quem está nele.
- Regra simples: **mire em 300 a 500 pessoas por servidor com plugins**, mesmo que ele aguente mais. A sobra é o que segura o TPS no dia do evento.
- Um processador com núcleos rápidos vale mais do que um com muitos núcleos: as regras do jogo andam num núcleo só por servidor.

## Lista para antes de abrir ao público

- [ ] `/timings 60` com gente (ou bots) em todos os modos: nenhum plugin com média acima de 2 ms por tick
- [ ] nada no `server.log` acima de 100 ms depois de o servidor aquecer
- [ ] `ignore_in` em todo plugin de minigame, `MoveWatch` em todo plugin com `on_move`
- [ ] teste de carga com o dobro da gente que você espera, com os plugins ligados
- [ ] todos entrando juntos, como no fim de uma manutenção: os TPS voltam a 20 em segundos
- [ ] `max-commands-per-sec` e `max-packets-per-sec` ligados
- [ ] cópia de segurança automática (`backup-interval`) e espaço em disco
- [ ] memória: o servidor cheio usa menos da metade da máquina
