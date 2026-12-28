# Progresso: servidor completo só com o Occator

Meta: fazer um servidor inteiro (BedWars, FFA, duels, rankup...) só com plugins do Occator.
`[x]` feito e testado · `[~]` em andamento · `[ ]` falta

## A. Base dos plugins
- [x] Chamadas síncronas (o plugin lê e muda o servidor na hora) e eventos com dados completos
- [x] Arquivos por plugin (`plugin_data/<Plugin>/`)

## B. API
- [x] Jogador: posição, vida, fome, velocidade, voo, efeitos, XP, esconder/mostrar, nametag, som, partícula
- [x] Item: nome, lore, encantamentos, dano, cor, inquebrável, dados próprios do plugin
- [x] Inventário: ler/gravar slots, armadura, mão secundária, contar, remover
- [x] Eventos de clique e craft no inventário, movimento, agachar/pular/voar, slot, placa, login
- [x] Mundo: blocos, preencher, criar (void/plano/normal), carregar, descarregar, copiar modelo, resetar, regras por mundo
- [x] Entidades de plugin: NPC, texto flutuante, item/bloco exposto, cliques, bola de fogo, evento de coleta
- [x] Combate por mundo: knockback, intervalo de golpes, alcance
- [x] Explosão com lista de blocos
- [x] Comandos com parâmetros conferidos, apelidos, permissão, pelo console e no lugar dos do servidor
- [x] Conversa entre plugins (`call_plugin`, `emit`, `depend:`), relógio, sorteio e ping
- [x] Teleporte, troca de mundo, qualquer comando, modo de jogo, abrir/fechar baú, atirar e curar (recusáveis); clique em bloco também no modo aventura
- [x] Conteúdo de baús, texto de placas, recarga de item, NPC com skin de PNG, de modelo próprio ou guardada de um jogador
- [x] Web e MySQL sem travar o servidor (`plugin-http`, `plugin-mysql`), desligados por padrão
- [x] eventos comparados com os que Minigames, Rankup e Practice usam no PocketMine; entraram balde, livro, efeito, mundo ligado/desligado e bloco que muda sozinho
- [x] balde respeita a proteção de quem só recusa quebrar/colocar (antes dava para derramar lava em terreno alheio); terrenos do Rankup protegem baús e seguram a água na borda

## C. Mods (`mods/`): blocos, itens e mobs novos por JSON
- [x] itens (ferramenta, armadura, comida, ovo) · [x] blocos (drops, luz, rotação, planta) · [x] mobs · [x] receitas
- [x] pacote de texturas gerado sozinho; testado nas três versões com `tools/run_mods.sh`
- [ ] conferir o visual num cliente de verdade

## D. Anti-cheat do servidor
- [x] movimento · [x] combate (alcance, mira, aura, ritmo dos cliques) · [x] blocos · [x] pacotes · [x] evento `on_cheat`
- [x] bots honestos com lag e trapaceiros nas três versões: `tools/run_anticheat.sh`; padrão `anticheat=alert` (só avisa)
- [ ] ver com jogadores de verdade antes de usar `on`

## E. BedWars (`plugins-exemplo/BedWars`)
- [x] filas, gaiolas, escolha de time · [x] geradores · [x] lojas · [x] camas, respawn, abate final · [x] melhorias e armadilhas
- [x] itens especiais · [x] eventos da partida · [x] espectador · [x] fim e reset do mapa
- [x] loja por categorias com favoritos, bater no baú para depositar, morto sem corpo (`ghost`), sem crafting, blocos pequenos girando nos geradores
- [x] quem cai com a cama de pé tem 60 s para voltar à partida
- [x] partida completa por bots (solo e em equipes) nas três versões: `tools/run_bedwars.sh [teams | real <Mapa>]`
- [ ] conferir o visual num cliente de verdade

## F. Practice (`plugins-exemplo/Practice`)
- [x] FFA por modo, duelos por fila (ELO mais próximo) e por desafio, NoDebuff, Gapple, Sopa, Boxe e Sumo
- [x] marca de combate, sair no combate dá o abate, placar, ranking, perfil; bots nas três versões: `tools/run_practice.sh`

## G. Rankup (`plugins-exemplo/Rankup`)
- [x] minas por rank que se refazem, venda, picareta, cofre, terrenos, economia para outros plugins; bots nas três versões: `tools/run_rankup.sh`
- [x] o que faltava na API para ele: menu com espaços livres, drops alteráveis, blocos só para um jogador, preencher sorteando
- [x] `kill`/`systemctl stop` agora salva tudo (antes só `stop` e Ctrl+C)

## Lobby (`plugins-exemplo/Lobby`)
- [x] NPC por modo, impulso, rankings, bússola e placar; os modos respondem `online` e `top`: `tools/run_lobby.sh <pasta>`
- [ ] HG

## H. Desempenho e rede
- [x] `tools/run_load.sh [bots] [segundos]`: 150 bots no mesmo FFA = 23% de um núcleo e 138 MB (PC de desenvolvimento)
- [x] buffer do socket de 8 MB: na entrada de 80 bots, 3.629 pacotes perdidos viraram 0
- [x] sufocar só dentro de cubo cheio (antes portas, cercas, escadas e vidro tiravam vida)
- [x] quem caiu volta com o mesmo nome assim que a conexão velha fica 3 s quieta (antes ~15 s), com tudo o que tinha: `tools/rejoin_test.py`
- [x] entrar e sair sem parar (683 visitas em 400 s): memória estável em 108 MB: `tools/run_load.sh churn [segundos]`
- [x] pacotes estragados não derrubam o servidor (277 mil em quatro rodadas, nenhuma queda): `tools/run_fuzz.sh [segundos] [semente]`
- [x] 7 partidas de BedWars cheias ao mesmo tempo (56 bots), 3 rodadas: 9% de um núcleo, 137 MB sem crescer: `tools/run_bedwars.sh many [rodadas]`
- [x] os 10 mapas lotados no maior modo (144 bots): 25% de um núcleo, 177 MB: `tools/run_bedwars.sh full`. Achou e corrigiu: partidas
  começando no mesmo tick estouravam o limite de instruções e o plugin era desligado
- [x] lixo mandado para a porta não enche mais o log (até 40 linhas por segundo da rede)
- [x] reconectar pela mesma porta não deixa jogador fantasma; endereço falsificado não derruba ninguém (cookie do RakNet, pedido só quando preciso); limite de conexões pela metade e de quem não confirma o que recebe

## Situação em 22/12
- Todos os blocos do jogo (1.26.70) existem; mapas de versões antigas são convertidos e cada cliente recebe o que conhece:
  `occator check-maps [pasta]` lista o que faltar. Paletas oficiais conferidas com `OCCATOR_PALETTES=<pasta>` nos testes.
- Sensação de jogo, testada em `tools/feel_test.py`: um formulário por vez, rachaduras só no bloco minerado, item preso sem
  marca vermelha, regra `crafting`, `ghost`, bola de fogo rebatível.
- Feito: base síncrona dos plugins (pedido respondido na hora, eventos que o plugin altera), regras por mundo,
  causa e autor de cada dano, explosão configurável com evento, mundos que descarregam/copiam/resetam.
- Animações que os outros veem, testadas em `tools/animations_test.py`: braço (evento de entidade, como o PocketMine; também em
  mobs e em golpe recusado), usar item (comer, arco, besta, tridente, lança), crítico e arma encantada, bolhas dos efeitos,
  poção de invisibilidade (antes não escondia ninguém), montado, giro do Riptide, poses, emotes, dano e morte.
- `ceres-plugin` tem os tipos: `Item`, `Player`, `World`, `Storage`, eventos alteráveis (dano, morte, renascer, explosão...).
- Anti-cheat, eventos, comandos, plugins entre si, web e MySQL feitos, testados nas três versões e documentados em `site/src`.
- Falta ver num cliente de verdade: visual dos menus, NPCs e mods, e falsos positivos do anti-cheat.
- `tools/api_test.py` testa cada pedido da API com um bot (comando `/api <json>` do plugin de teste).
- Testes: `CERES_BUILD=target/novo/release bash tools/run_tests_parallel.sh` (partes em paralelo).
- **Decisão do dono em 22/12: o survival normal fica de lado** (haverá outro sistema depois). O servidor nasce como
  base customizável, no estilo do PocketMine: `survival=off` é o padrão e cada parte é regra por mundo. Não gastar tempo
  com mobs/plantas vanilla. Falhas antigas de `mobs_test.py` (cogumelo gigante, esqueleto) não são prioridade.
- 23/12: API de skin (ler, trocar, devolver e costurar modelos do Blockbench: `Skin::wearing`), permissões dadas por plugin
  (`set_permissions`), bússola (`set_compass`), nome na lista de jogadores, bloco mais alto (`top_block`) e evento da vara
  de pesca (`on_reel`): é a base para plugins de grupos, cosméticos e HG.

## Situação em 27/12
- **Rede refeita**: uma thread lê, várias escrevem, comprimem e criptografam; o tick não espera por disco, login nem rede.
  Cada pacote só vai para quem precisa dele, e o que muitos recebem é feito uma vez.
- **Teste de carga novo** (`tools/run_crowd.sh`): bots em Rust que jogam como gente e mandam todos os pacotes que o jogo manda,
  com ping, variação e perdas de conexões reais. Números em `site/src/pt/performance.html`.
- **Métricas**: `/metrics`, `metrics=on` (uma linha por segundo) e avisos de tick lento com o motivo no `server.log`.
- **Anti-cheat refeito**: cada golpe é medido na tela de quem bateu; mira, ritmo dos cliques, blocos, pacotes. Conferido com
  bots honestos com lag, com 17 tipos de trapaça e com golpes gravados de jogos de verdade. Continua em `alert` por padrão.
- **Pacotes conferidos com a documentação da Mojang** nas três versões (`tools/protocol_schemas.sh`, `tools/protocol_check.py`).
- NetherNet também por HTTPS (`nethernet-tls-cert`).
- Falta: jogadores de verdade, medir se alguém é visto tremendo ou travando num servidor cheio, e o que está em "Para o lançamento
  oficial" no [ROADMAP.md](ROADMAP.md).
- **Executável com painel** (27/12 à noite, escolha do dono: painel como padrão e console colorido no mesmo arquivo):
  `src/console/` (painel em ratatui, console simples, linhas), `src/setup.rs` (perguntas da primeira vez), `src/embedded.rs` +
  `build.rs` (dados do jogo dentro do executável), `src/args.rs`, `src/lang.rs` (`tr!("português", "english")`).
  O jogo só entrega linhas e um resumo por segundo; nunca espera o terminal. Saída para arquivo continua como sempre foi.
- **`/timings`** (`server/timings.rs`): custo de cada evento de cada plugin, sem o tempo dos outros plugins chamados no meio.
- **Mundos que chegam** (`server/arrivals.rs`): pasta ou `.mcworld` em `worlds/` aparece sem reiniciar; `/world copy`.
- O `.exe` foi compilado e aberto no Wine (cria mundo, comandos, desliga salvando). Falta ver o painel num Windows de verdade.
