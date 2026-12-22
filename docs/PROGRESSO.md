# Progresso: servidor completo só com o Occator

Meta: fazer um servidor inteiro (BedWars, FFA, duels, rankup...) só com plugins do Occator.
`[x]` feito e testado · `[~]` em andamento · `[ ]` falta

## A. Base dos plugins
- [~] Chamadas síncronas (o plugin lê e muda o servidor na hora) e eventos com dados completos
- [ ] Arquivos e configuração por plugin (`plugin_data/<Plugin>/`)

## B. API
- [ ] Jogador: posição, vida, fome, velocidade, voo, efeitos, XP, esconder/mostrar, nametag, som, partícula
- [ ] Item: nome, lore, encantamentos, dano, cor, inquebrável, dados próprios do plugin
- [ ] Inventário: ler/gravar slots, armadura, mão secundária, contar, remover; eventos de clique e craft
- [ ] Mundo: blocos, preencher, criar (void/plano/normal), carregar, descarregar, copiar modelo, resetar, regras por mundo
- [ ] Entidades de plugin: NPC, texto flutuante, item/bloco exposto, projétil com evento de acerto
- [ ] Combate por mundo: knockback, intervalo de golpes, alcance
- [ ] Explosão com lista de blocos

## C. Mods (`mods/`): blocos, itens e mobs novos por JSON
- [ ] itens · [ ] blocos · [ ] entidades

## D. Anti-cheat do servidor
- [ ] movimento (velocidade, voo, timer) · [ ] combate (alcance, cps, aura) · [ ] blocos · [ ] evento para plugins

## E. BedWars (`plugins-exemplo/BedWars`)
- [ ] filas e gaiolas · [ ] geradores · [ ] lojas · [ ] camas/respawn/final kill · [ ] melhorias e armadilhas
- [ ] itens especiais · [ ] eventos da partida · [ ] espectador · [ ] fim e reset do mapa · [ ] partida completa por bots

## Situação em 22/12, 13h30
- Feito: base síncrona dos plugins (pedido respondido na hora, eventos que o plugin altera), regras por mundo,
  causa e autor de cada dano, explosão configurável com evento, mundos que descarregam/copiam/resetam.
- Próximo: `plugins/api/` por assunto (jogador, inventário, item, mundo, entidade), `ceres-plugin` e depois o BedWars.
- Testes: `CERES_BUILD=target/novo/release bash tools/run_tests_parallel.sh` (partes em paralelo).
- Falhas que já existiam antes destas mudanças, em `mobs_test.py`: cogumelo gigante com farinha de osso (sempre) e
  esqueleto que atira ou acerta (às vezes). Corrigir.
