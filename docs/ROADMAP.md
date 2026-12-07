# Roadmap

O objetivo é um servidor Bedrock em Rust com comportamento vanilla e uma API de plugins no estilo PocketMine.
Cada item é pequeno o bastante para ser feito, testado e commitado sozinho.

**Legenda:** `[x]` feito · `[~]` parcial · `[ ]` a fazer
**Prioridade:** 🔴 bloqueia jogar · 🟠 importante · 🟢 desejável

As fases são uma ordem sugerida, não uma regra. Itens de fases diferentes podem andar juntos quando fizer sentido.

---

## Fase 0: entrar no servidor ✅

- [x] RakNet: handshake, confiabilidade, ordenação, fragmentação, ACK/NACK, reenvio
- [x] NetherNet: sinalização HTTP (`/v1/join`), WebRTC (ICE/DTLS/SCTP), identidade ES384 no SDP
- [x] Candidatos ICE: oferecidos pelo cliente + inferidos pelo IP público
- [x] Login até o spawn (NetworkSettings, Login, packs, StartGame, chunks, PlayStatus)
- [x] Leitura de mundos LevelDB (subchunks v1/v8/v9, biomas 3D)
- [x] Multiworld: carregar todas as pastas de `worlds/`
- [x] Cache do batch comprimido de cada chunk, compartilhado entre jogadores
- [x] Workspace organizado em crates, testes com bots em servidor isolado

---

## Fase 1: jogável (em andamento)

### Jogadores

- [x] Lista de jogadores com skin (incluindo persona, capa, animações)
- [x] Ver outros jogadores: AddPlayer, MovePlayer, RemoveActor
- [x] Chat e mensagens de entrar/sair
- [x] Atributos padrão (vida, fome, velocidade...)
- [x] Abilities: voo no criativo
- [x] 🔴 Gamemode por jogador (hoje é um só para o servidor)
- [x] 🟠 Animações: braço balançando (Animate), agachar, correr, nadar (SetActorData por jogador)
- [x] 🟠 Item na mão visível para os outros (MobEquipment)
- [x] 🟠 Armadura visível para os outros (MobArmorEquipment)
- [x] 🟠 Nametag, cor e permissão de operador
- [x] 🟢 Emotes
- [x] 🟢 Trocar skin em jogo (PlayerSkin)

### Blocos

- [x] Quebrar (PlayerAuthInput / criativo), visível para todos
- [x] Colocar (InventoryTransaction), com alcance e espaço livre
- [x] Reenviar o bloco real quando a ação é recusada
- [x] Salvar no LevelDB a cada 5 s (subchunk v8, chunk v42)
- [x] 🔴 Orientação ao colocar: escadas, troncos, baús, fornalhas, portas, lajes
- [x] 🔴 Blocos substituíveis: grama alta, água, lava, neve fina, ar
- [x] 🟠 Colisão: não colocar dentro de jogadores e entidades
- [x] 🟠 Blocos de duas partes: portas (abrem inteiras; de ferro não abrem com a mão), camas (cor no block entity), plantas altas
- [~] 🟠 Lajes duplas ✔, encaixe de cercas, muros e painéis de vidro (estados de conexão)
- [x] 🟠 Tempo de quebra no survival: dureza, ferramenta certa, tier, Eficiência (quebrar rápido demais é recusado; sem drop sem a ferramenta certa) · efeitos (pressa, cansaço) depois
- [x] 🟠 Rachaduras ao quebrar (LevelEvent) e partículas/sons de quebrar e colocar; partículas de batida enquanto minera; partículas de quebra também para quem quebrou
- [x] 🟢 Pegar bloco com o botão do meio (BlockPickRequest)

### Inventário

- [x] Menu criativo (2221 itens, 128 grupos)
- [x] Abrir e fechar o próprio inventário
- [x] ItemStackRequest: criar, mover, dividir, trocar, descartar, com resposta por slot
- [x] 🔴 Itens reais no servidor: id, meta, NBT, tamanho máximo da pilha
- [x] 🔴 Item na mão (hotbar selecionada, MobEquipment)
- [x] 🟠 Inventário de sobrevivência com regras (sem criar itens do nada)
- [x] 🟠 Armadura e mão secundária
- [x] 🟠 Salvar o inventário do jogador (em NBT por jogador)
- [x] 🟠 Largar itens no chão (entidades de item com física, fusão e coleta)
- [x] 🟢 Craft 2x2 no inventário

### Comandos

- [x] 🔴 Ler CommandRequest e responder (CommandOutput / mensagem)
- [x] 🔴 AvailableCommands: lista e autocompletar ao digitar `/`
- [x] `/gamemode`, `/tp`, `/list`, `/say`, `/help`
- [x] 🔴 `/give` (itens reais no inventário)
- [x] 🔴 `/world` (trocar/criar mundo) e `/worlds` (listar)
- [~] 🟠 `/time` ✔, `/weather` ✔, `/kill` ✔, `/clear` ✔, `/setworldspawn` ✔, `/spawnpoint` ✔, `/difficulty` ✔, `/effect` ✔
- [x] 🟠 `/op`, `/deop`, `/stop`, `/save-all`, `/kick`, `/ban`, `/pardon`, `/whitelist`
- [~] 🟠 Seletores: `@p`, `@a`, `@s`, `@r` ✔ · `@e` com argumentos
- [x] 🟢 Comandos pelo console do servidor (stdin)

### Segurança e conexão

- [x] 🔴 Verificar o login Xbox: token OpenID (RS256, chaves da Mojang), emissor, público, validade e assinatura ES384 dos dados do cliente (`xbox-auth`)
- [x] 🔴 Criptografia do login (ECDH + AES-256-CTR, `encryption`): prova que quem entra tem a chave do token; vetores conferidos com o axolotl-stack (jolyne)
- [x] 🔴 XUID e gamertag verificados (vêm do token assinado pela Mojang)
- [x] 🔴 NetherNet: identidade assinada na oferta (`a=identity`) ligada ao login (mesma `cpk`), impede reusar token de outro (`nethernet-require-identity`)
- [ ] 🟢 Criptografia no RakNet (ECDH P-384 + AES-256-CTR). O Altay já não usa; só vale se o cliente ainda aceitar
- [x] 🟠 Identidade do NetherNet persistente (chave salva em disco)
- [x] 🔴 NetherNet pela internet: IP público anunciado (o endereço digitado ou `nethernet-public-ip`), mídia numa faixa UDP fixa (`nethernet-udp-ports`) para encaminhar no roteador
- [ ] 🟠 TLS na sinalização do NetherNet (o cliente tenta TLS primeiro)
- [x] 🟠 Proteção contra flood: limite de pacotes por segundo, tamanho máximo de batch
- [x] 🟠 Desconectar com motivo traduzido (kick, ban, whitelist, servidor cheio, versão errada)
- [ ] 🟢 Descoberta do NetherNet na LAN (UDP 7551)
- [x] 🟢 Ping RakNet com contagem real e `server-portv6`

### Mundo

- [x] Quebrar/colocar persistentes
- [x] 🔴 Salvar ao desligar (Ctrl+C / `/stop`) sem perder nada
- [x] 🟠 Baús, placas, fornalhas etc. (block entities da chave 0x31) enviados nos chunks + edição de placas
- [x] 🟠 Entidades salvas nos chunks (0x32) preservadas ao salvar
- [x] 🟠 Dia e noite (SetTime, `doDaylightCycle`)
- [x] 🟠 Spawn seguro (achar o chão em vez de y fixo)
- [~] 🟠 Trocar de mundo ✔ e de dimensão (ChangeDimension)
- [x] 🟢 Criar mundo novo vazio/plano pelo servidor (`/world create`)
- [x] 🟢 Ler e escrever `level.dat` (spawn, tempo, gamerules)

---

## Fase 2: survival

### Vida e combate

- [x] Dano: queda ✔, vazio ✔, lava ✔, fogo e queimar ✔, afogamento (bolhas de ar) ✔, sufocar ✔, fome ✔
- [x] Morte e respawn (tela de morte, spawnpoint pessoal, keepInventory)
- [x] Regeneração natural ✔ · fome, saturação, exaustão ✔ (correr, pular, lutar, apanhar, minerar; morrer de fome conforme a dificuldade)
- [x] Combate PvP: dano por item, knockback, crítico, cooldown
- [x] Armadura: proteção ✔ · durabilidade ✔ (gasta ao levar dano, quebra)
- [x] Efeitos (MobEffect): duração, nível, velocidade/lentidão, pressa/cansaço na mineração, força/fraqueza, resistência, absorção, regeneração, veneno, wither, fome, instantâneos; maçã dourada, baiacu, leite
- [~] Encantamentos ✔: Afiada, Repulsão, Proteção, Peso-Pena, Eficiência, Inquebrável, Toque Suave, Fortuna, `/enchant` · Aspecto Flamejante, Pilhagem, Espinhos, mesa de encantamento
- [x] Comida ✔ (tabela vanilla, tempo de comer conferido no servidor, tigela/garrafa de volta), leite ✔, poções de beber ✔ (todos os 47 tipos, durações vanilla), poções arremessáveis ✔ (raio de 4 blocos, mais forte perto) · poção persistente vira nuvem (hoje: arremessável fraca)
- [~] Experiência ✔ (níveis vanilla, orbes que voam até o jogador, XP de minérios, perde e solta ao morrer, `/xp`, salvo no jogador) · gasto em encantar/bigorna, XP da fornalha

- [x] Blocos com gravidade: areia, cascalho, pó de concreto, bigorna (entidade caindo, vira bloco ao pousar ou item se o lugar estiver ocupado)

- [x] Água e lava escorrendo: cai primeiro, espalha (água 7, lava 3), seca sem fonte, fonte infinita, obsidiana/pedregulho/pedra quando se encontram

- [x] Drops vanilla dos blocos: minérios (diamante, carvão, ferro bruto...), pedra → pedregulho, grama → terra, vidro/gelo → nada, folhas, cascalho, grama alta; Toque Suave e Fortuna

- [x] Agricultura: sementes, cenoura, batata e beterraba na terra arada, crescimento por random ticks perto dos jogadores, farinha de osso, colheita conforme o estágio; fogo apaga sozinho

- [x] Camas: definem o ponto de renascimento; à noite ou em tempestade o jogador deita; todos dormindo por 5 s pula a noite e limpa a chuva

### Itens

- [x] Durabilidade de ferramentas e armas (NBT `Damage`, Inquebrável, quebra com som)
- [~] Projéteis ✔: arco (força pelo tempo, flechas, Força/Impacto/Infinidade), bola de neve, ovo, pérola do fim (teleporta, 5 de dano) · besta, tridente
- [~] Baldes de água e lava ✔ (encher, esvaziar, pilha de baldes) · leite (vaca), peixes
- [x] Isqueiro ✔, enxada ✔ (terra arada), pá ✔ (caminho), machado ✔ (descascar), tesoura ✔ (folhas, teia, grama, cipó)
- [~] Livros ✔, mapas ✔ · bússola, relógio
- [~] Fogos de artifício ✔ (lançar de um bloco, explodir com as cores do item, dano perto), élitro ✔ (planar não conta como queda, gasta 1 por segundo, para com 1 de durabilidade), impulso do foguete planando (enviado pelo servidor; testar no cliente real)

- [x] Totem da imortalidade (1 de vida, regeneração II, absorção II, resistência ao fogo, animação; não salva do vazio)
- [x] Escudo: agachado e de frente bloqueia golpes e flechas, gasta durabilidade, machado derruba o escudo por 5 s

- [x] Sons vanilla enviados pelo servidor: abrir/fechar baú, barril e shulker; encher/esvaziar balde; enxada/pá/machado (`item.use.on`); comer (partículas e mastigar para quem está perto) e arroto; golpe forte; portas e alçapões; escudo; totem; poções

- [x] Vestir armadura pela mão (clique no ar ou em bloco; troca com a peça vestida; élitro, casco de tartaruga, abóbora e cabeças), com o som de equipar do material

- [x] Bloco de notas (25 tons, 16 instrumentos pelo bloco de baixo, toca ao usar e ao bater) e jukebox (todos os discos, solta o disco ao usar de novo ou quebrar)

### Blocos com interface

- [x] Baú ✔, barril ✔, shulker box ✔ (abrir, mover itens, vários jogadores no mesmo baú, salvar no formato vanilla, derrubar ao quebrar), baú duplo ✔ (pairx/pairz vanilla, 54 slots, cada metade guarda os seus itens)
- [x] Bigorna: renomear (1 nível), consertar com material (25% por unidade) ou com outro item igual (+12%), juntar encantamentos (livros também), penalidade de uso, caro demais a partir de 40, desgaste da bigorna (12%)
- [x] Rebolo: tira encantamentos (maldições ficam), devolve XP, junta dois itens iguais somando durabilidade +5%, livro encantado vira livro; resultado decidido no servidor
- [x] Caldeirão: baldes de água e lava enchem e esvaziam, frasco tira água de 2 em 2, garrafa de água devolve, apaga quem está pegando fogo
- [x] Mesa de encantamento: estantes (até 15, com o espaço livre), 3 opções com custo e encantamentos vanilla por poder e encantabilidade, nível e lápis conferidos no servidor, livro vira livro encantado
- [x] Bancada de trabalho e receitas (CraftingData a partir de recipes.json, receita conferida no servidor)
- [~] Fornalha, alto-forno, defumador ✔ (receitas vanilla, combustível, progresso, bloco aceso, formato vanilla) · retomar fornalhas acesas ✔ · XP da fornalha
- [~] Cortador de pedra ✔ (receitas vanilla conferidas no servidor) · tear
- [x] Suporte de poções: 210 misturas vanilla + pólvora (arremessável) e bafo do dragão (persistente), pó de blaze = 20 preparos, 20 s por preparo, frascos aparecem no bloco, formato vanilla
- [x] Mesa de cartografia ✔, mesa de ferraria ✔ (netherite mantendo dano, nome e encantamentos; acabamentos de armadura com padrão e material; receitas no CraftingData e conferidas no servidor)
- [~] Funil ✔ (puxa de cima e de itens no chão, empurra para onde aponta, fornalhas: entrada/combustível/resultado) · redstone no funil, dispensador, ejetor
- [x] Baú do fim ✔ (27 slots por jogador, salvos no jogador; o bloco solta 8 obsidianas), beacon ✔ (pirâmide de 1 a 4 camadas, céu aberto, pagamento com lingote/diamante/esmeralda, poderes por camada, alcance e duração vanilla), suporte de poções ✔

### Física de blocos

- [ ] Areia, cascalho e pó de concreto caindo (entidade de bloco caindo)
- [ ] Água e lava fluindo, fonte infinita, pedra/obsidiana na mistura
- [ ] Fogo espalhando e queimando
- [ ] Plantas: crescimento, colheita, pó de osso, sementes
- [ ] Árvores: mudas crescendo, folhas caindo
- [ ] Gelo derretendo, neve acumulando
- [ ] Grama e micélio espalhando
- [ ] Ticks aleatórios e agendados (salvos em 0x33 / 0x3a)

### Redstone

- [x] Pó de redstone e propagação de sinal
- [x] Tocha, repetidor, comparador, alavanca, botões, placas de pressão
- [x] Pistões e pistões grudentos (até 12 blocos, imóveis param, sem colisão quebram, empurram jogadores e mobs; braço desenhado pelo PistonArm) · blocos de slime/mel grudando, animação de 2 ticks
- [x] Portas, alçapões, portões com sinal
- [~] Lâmpada ✔, observador ✔, sensor de luz ✔, trilhos ativadores ✔ · alvo, campainha
- [x] Bloco de nota, TNT

### Clima e luz

- [ ] Chuva, neve, trovoada (LevelEvent), raios
- [ ] Iluminação (para spawn de mobs e crescimento de plantas)

---

## Fase 3: entidades e mobs

### Base

- [ ] ECS (bevy_ecs ou hecs) para entidades
- [ ] Física: gravidade, colisão com blocos, atrito, água
- [ ] Movimento enviado aos jogadores (MoveActorDelta, SetActorMotion)
- [ ] Itens no chão: jogar, pegar, juntar, sumir após 5 min
- [ ] Orbes de XP
- [ ] Salvar e carregar entidades dos chunks
- [ ] Hitbox e interação (atacar, usar item em entidade)

### Mobs

IA data-driven: o servidor lê o behavior pack vanilla (`data/behavior/`) e os packs de `behavior_packs/`.

- [x] Entidades do pack: componentes, component groups, eventos (add/remove, randomize, sequence, first_valid, trigger, set_property), propriedades, filtros (incluindo a sintaxe antiga AND/OR)
- [x] Goals `minecraft:behavior.*` por prioridade com controles move/look/jump/target (todos os tipos do pack mapeados; os de montaria, troca e portas não fazem nada ainda)
- [x] Pathfinding A* em grade para mobs terrestres; nado e voo em 3D; escalar (aranhas); pulos e degraus
- [x] Combate: corpo a corpo, à distância com projéteis lidos do pack (flechas com efeito, bolas de fogo, crânios, bala do shulker, cuspe, poções), feixe do guardião, grito sônico, explosões (creeper, bola de fogo) com `mob-griefing`
- [x] Sensores: ambiente, entidades, alvo próximo, dano; temporizadores, transformações (zumbi → afogado...), raiva compartilhada, queimar no sol, afogar, lava, queda
- [x] Animais: tentação, criação, filhotes crescendo, seguir os pais, domar, sentar, seguir o dono e se teletransportar, curar, ovos, tosquia, ordenha, comer grama
- [x] Loot tables e equipamento (tabelas de equipamento, chance de drop, looting, cozidos quando em chamas), XP por Molang
- [x] Spawn natural pelas spawn rules (biome tags, luz estimada, dificuldade, altura, bloco do chão, densidade, bandos, permute_type) e despawn por distância
- [x] Ender Dragon voando em círculo, investindo e cuspindo bola de fogo do dragão (sem o End e sem a barra de chefe)
- [ ] Luz de verdade (hoje é uma estimativa: céu pela hora do dia + blocos que emitem luz por perto)
- [ ] Barra de vida de chefe (BossEvent), propriedades sincronizadas com o cliente (variantes de clima)
- [~] Aldeões: profissões ✔ (pelo pack), trocas ✔ (tabelas vanilla com níveis, escolhas, encantamentos, livros, poções; conferidas no servidor; XP do aldeão e do jogador; reabastece a cada meio dia; salvas no mobs.json) · aldeias, preço por reputação, patrulhas e invasões
- [x] Montaria e veículos: cavalo, porco com sela, barco, carrinho de mina
- [ ] Salvar mobs como entidades LevelDB (hoje em `mobs.json`)

---

## Fase 4: geração de mundo

- [x] Gerador plano configurável (camadas no formato `FlatWorldLayers` do BDS, bioma): `/world create <nome> flat bedrock,2*dirt,grass_block`
- [x] Gerador void (para lobby e minigames)
- [x] Ruído (Perlin) e relevo: `/world create <nome> normal [semente]` (oceanos, praias, planícies, florestas, taiga, neve, deserto, savana, montanhas; ~2 ms por chunk)
- [x] Biomas e distribuição (temperatura e umidade; biomas gravados no chunk)
- [~] Cavernas ✔ (com lava no fundo), minérios ✔ (por profundidade, variantes de deepslate) · lagos, aquíferos
- [x] Árvores (carvalho, bétula, pinheiro, acácia) e vegetação (grama, flores, cacto, arbusto seco, neve)
- [ ] Estruturas (vilas, templos, fortalezas) a partir de arquivos de estrutura
- [ ] Nether e End
- [ ] Geração em threads separadas
- [ ] Alternativa: pré-gerar no BDS e só carregar (já suportado pelo formato)

---

## Fase 5: plataforma e plugins

### Arquitetura

- [ ] Uma thread de tick por mundo
- [ ] Pool de threads para carregar, comprimir e salvar chunks
- [ ] Barramento de eventos (PlayerJoin, BlockBreak, Chat, Damage...)
- [ ] Eventos canceláveis e prioridades (feito para plugins: chat, quebrar/colocar bloco, dano e ataque; faltam prioridades e mais eventos)
- [x] Agendador de tarefas para plugins (atraso e repetição; param quando o plugin desliga). Assíncrono fica para depois
- [ ] Configuração em YAML/TOML (além do `server.properties`)

### API de plugins

- [x] 🔴 Plugins em **Rust compilado para WASM** (decidido, base pronta: `crates/ceres-plugin`, wasmi com limite de instruções e memória; ver docs/PLUGINS.md): rápido, isolado (um erro no plugin não derruba o servidor), não quebra quando o servidor atualiza
- [x] 🔴 Plugin em pasta (`plugins/Nome/` com `plugin.yml` + código): o servidor compila sozinho com `cargo` ao ligar e no `/reload`; para produção, só o `.wasm`
- [x] 🔴 `/reload` sem desligar o servidor, e `/plugin enable|disable <nome>` com o servidor rodando
- [ ] 🔴 Desligar um plugin limpa tudo o que ele registrou: comandos, eventos, tarefas agendadas, menus e formulários abertos (sem resto e sem crash). Feito para comandos, eventos e menus; falta para tarefas e formulários (quando existirem)
- [ ] 🟢 Opcional, depois: scripts em JavaScript (QuickJS) sobre a mesma API, para coisas rápidas sem compilar
- [ ] API: jogadores, mundos, blocos, itens, entidades, comandos, eventos, mensagens
- [x] Formulários (ModalForm, CustomForm, SimpleForm) para plugins, com a resposta conferida pelo servidor; DDUI fica para depois
- [x] 🔴 Menus de baú sem baú visível: inventário de uma entidade invisível só para o jogador (27 slots; 54 não: testado no cliente com carrinho, npc, armor_stand, minecart, zombie e chest_boat, todos mostram 27 ou não abrem; mais itens = páginas); nada aparece em terceira pessoa; cliques viram ações e ninguém tira os itens
- [x] 🔴 Menu continua aberto ao teleportar, andar ou voar: a entidade invisível segue o jogador a cada tick (testar no cliente real)
- [x] Scoreboard lateral, bossbar, títulos e actionbar para plugins (toasts pelo comando /toast)
- [x] 🔴 NoClip sem ser espectador ✔ (`/noclip`): atravessa blocos e voa em qualquer modo de jogo, blocos podem ser colocados onde o jogador está, sem dano de sufocamento; vira `player.set_noclip()` na API de plugins
- [ ] ⚪ (deixado de fora a pedido) Controle de nado/engatinhar por jogador. Pesquisado e testado no cliente real: não existe pacote para proibir; a pose e a altura da câmera são do cliente (colisão calculada nele). Recusar a pose só muda o que os outros veem (a câmera do jogador ainda deita). Para engatinhar, o que funciona é devolver o jogador à última posição em pé enquanto o cliente disser que está engatinhando (precisa acompanhar a pose real do cliente separada da do servidor). Pacote de comportamento não chega mais ao cliente (2225: ResourcePacksInfo só lista pacotes de textura); pacote de textura só troca a animação, não a câmera. Nado só começa correndo debaixo d'água: só daria impedindo a corrida (fome baixa/cegueira), visível demais.
- [ ] Armazenamento por plugin (arquivo e banco de dados)
- [x] Permissões por jogador (grupos) consultadas pelo plugin com `has_permission`
- [ ] Documentação e plugins de exemplo

### Administração

- [x] Sistema de permissões (grupos, herança, curingas, negação) em `permissions.json`, `/perm`, usado pelos comandos e por `player.has_permission()` nos plugins
- [ ] Whitelist, bans por nome/IP/XUID
- [ ] Console interativo com histórico e autocompletar
- [ ] Logs em arquivo com rotação
- [x] Métricas: `/tps` com TPS real de 5 s e 1 min, tempo médio e pior de tick, memória, jogadores, chunks, mobs, itens; aviso de tick lento no console
- [ ] Painel web ou RCON
- [x] Backup automático de mundos e jogadores (`backup-interval`, `backup-keep`, `/backup`, `/backup list`; tabelas LevelDB por hard link)

### Rede e escala

- [ ] Transferir jogador entre servidores (Transfer)
- [ ] Modo proxy / várias instâncias (lobby, rankup, minigames)
- [x] Resource packs do servidor (enviar e forçar, pasta `resource_packs/`, download em pedaços com SHA-256). Behavior packs não vão mais ao cliente no protocolo 2225
- [ ] Itens e blocos customizados (component-based)
- [ ] Entidades customizadas
- [ ] Suporte a várias versões do protocolo ao mesmo tempo (multiversion)
- [ ] Anti-cheat: velocidade, voo, alcance, quebrar rápido, kill aura

---

## Fase 6: qualidade

- [ ] Testes unitários de codec (NBT, varints, paletas, SDP)
- [ ] Testes de integração com bots no CI (GitHub Actions)
- [ ] Builds de release para Windows e Linux no GitHub
- [ ] Imagem Docker
- [ ] Benchmarks: chunks/s, jogadores simultâneos, uso de CPU e memória
- [ ] Fuzzing dos decodificadores de pacote
- [ ] Documentação de uso (instalar, configurar, atualizar)
- [ ] Guia de contribuição

---

## Rankup CeresMC (como plugins, quando a API existir)

- [ ] Economia (moedas, saldo, transferências)
- [ ] Ranks e progressão (rankup)
- [ ] Minas que se regeneram
- [ ] Terrenos (plots) e proteção de área
- [ ] Lojas (NPC, placas, formulários)
- [ ] Kits, homes, warps, tpa
- [ ] Clãs/facções
- [ ] Leilão e mercado
- [ ] Cosméticos (skins, partículas, efeitos de kill)
