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
- [ ] Eventos de clique e craft no inventário
- [x] Mundo: blocos, preencher, criar (void/plano/normal), carregar, descarregar, copiar modelo, resetar, regras por mundo
- [x] Entidades de plugin: NPC, texto flutuante, item/bloco exposto, cliques, bola de fogo, evento de coleta
- [x] Combate por mundo: knockback, intervalo de golpes, alcance
- [x] Explosão com lista de blocos

## C. Mods (`mods/`): blocos, itens e mobs novos por JSON
- [x] itens (ferramenta, armadura, comida, ovo) · [x] blocos (drops, luz, rotação, planta) · [x] mobs · [x] receitas
- [x] pacote de texturas gerado sozinho; testado nas três versões com `tools/run_mods.sh`
- [ ] conferir o visual num cliente de verdade

## D. Anti-cheat do servidor
- [x] movimento (velocidade, voo, timer, atravessar) · [x] combate (alcance, cps, aura, empurrão ignorado) · [x] evento `on_cheat`
- [x] bots honestos com lag e trapaceiros nas três versões: `tools/run_anticheat.sh`; padrão `anticheat=alert` (só avisa)
- [ ] ver com jogadores de verdade antes de usar `on`

## E. BedWars (`plugins-exemplo/BedWars`)
- [x] filas, gaiolas, escolha de time · [x] geradores · [x] lojas · [x] camas, respawn, abate final · [x] melhorias e armadilhas
- [x] itens especiais · [x] eventos da partida · [x] espectador · [x] fim e reset do mapa
- [x] partida completa por bots (solo e em equipes) nas três versões: `tools/run_bedwars.sh [teams | real <Mapa>]`
- [ ] conferir o visual num cliente de verdade

## Situação em 22/12, 13h30
- Feito: base síncrona dos plugins (pedido respondido na hora, eventos que o plugin altera), regras por mundo,
  causa e autor de cada dano, explosão configurável com evento, mundos que descarregam/copiam/resetam.
- `ceres-plugin` tem os tipos: `Item`, `Player`, `World`, `Storage`, eventos alteráveis (dano, morte, renascer, explosão...).
- Próximo: anti-cheat, eventos de inventário e craft; atualizar a API em `site/src`.
- `tools/api_test.py` testa cada pedido da API com um bot (comando `/api <json>` do plugin de teste).
- Testes: `CERES_BUILD=target/novo/release bash tools/run_tests_parallel.sh` (partes em paralelo).
- **Decisão do dono em 22/12: o survival normal fica de lado** (haverá outro sistema depois). O servidor nasce como
  base customizável, no estilo do PocketMine: `survival=off` é o padrão e cada parte é regra por mundo. Não gastar tempo
  com mobs/plantas vanilla. Falhas antigas de `mobs_test.py` (cogumelo gigante, esqueleto) não são prioridade.
