# Roadmap

O Occator é uma base de servidor Bedrock em Rust: rápida, que cabe em qualquer máquina, e em que **plugins decidem como o jogo funciona**. O alvo são redes de minigames, lobby, practice e rankup. O survival vanilla existe em boa parte, vem desligado (`survival=off`) e não é a prioridade.

**Legenda:** `[x]` feito e testado com bots · `[~]` parcial (o que falta está escrito) · `[ ]` a fazer

Atualizado em 01/01/2027. "Feito" quer dizer testado com bots nas três versões do Minecraft; o que ainda precisa ser visto no jogo de verdade está na primeira lista.

---

## Para o lançamento oficial

### Conferir com gente de verdade
- [ ] Anti-cheat em `alert` num servidor com jogadores: ver se alguém honesto é acusado antes de usar `on`
- [ ] Visual no Minecraft original: menus, NPCs, mods, animações, movimento dos outros jogadores
- [ ] NetherNet com jogadores de fora da rede local
- [ ] Um dia inteiro no ar com jogadores: memória, desconexões, avisos do `server.log`

### Distribuir
- [x] Executável de um arquivo só para Linux e Windows: dados do jogo dentro dele, perguntas na primeira vez, painel no terminal
- [x] Executáveis prontos no GitHub, para Linux e Windows, a partir da 0.2.0
- [x] Página de plugins no site, lida do GitHub, com uma base para começar (`Occator-Plugin-Base`)
- [~] Testes automáticos a cada mudança (GitHub Actions) · os testes do código; os com bots ainda rodam à mão
- [ ] Painel visto num Windows de verdade (o `.exe` só foi aberto no Wine)
- [ ] Imagem Docker
- [ ] Guia de contribuição

### Completar
- [ ] Descoberta do servidor na rede local por NetherNet (UDP 7551)
- [~] Mensagens do servidor em português e inglês (`language=`) · prontos: painel, primeira vez e `/timings`; faltam as respostas dos comandos
- [x] `server.log` recomeça quando passa de 32 MB
- [ ] `occator novo-plugin`: cria um plugin que já funciona
- [x] WorldEdit completo, como plugin ([Occator-WorldEdit](https://github.com/Rede-CeresMC/Occator-WorldEdit)) · com prévia da construção antes de colar (`//preview`)
- [ ] Receitas e encantamentos criados por plugins
- [ ] Arquivos YML nos plugins (JSON e MySQL já existem)
- [ ] Ver e mudar o inventário de quem está offline
- [x] Idioma do jogador, para os plugins
- [ ] Próxima versão do Minecraft, assim que sair

---

## Rede e versões
- [x] RakNet: confiabilidade, ordem, fragmentação, reenvio, criptografia, IPv6, cookie contra endereço falsificado
- [x] Uma thread lê a rede e várias enviam: a compressão e o reenvio não seguram o jogo
- [x] NetherNet (WebRTC): sinalização por HTTP e HTTPS (`nethernet-tls-cert`), identidade assinada, faixa de portas fixa, IP público
- [x] Minecraft 1.26.50, 1.26.60 e 1.26.70 ao mesmo tempo
- [x] Login Xbox conferido, criptografia do login, XUID e gamertag verificados
- [x] Proteção contra flood, pacotes estragados (`tools/run_fuzz.sh`) e conexões pela metade
- [x] Atrás de um proxy: conta, endereço e ping verdadeiros (`proxies=`); `/transfer` entre servidores
- [x] Pacotes de textura com download em pedaços

## Desempenho
- [x] Cada pacote só vai para quem precisa dele (quem vê o jogador, quem tem o lugar)
- [x] O que muitos recebem é escrito e comprimido uma vez
- [x] Mundos, jogadores, logins e geração em threads próprias: o disco não para o jogo
- [x] Limites por servidor, mundo e jogador para celulares fracos (distâncias, mobs, jogadores na tela, gramas)
- [x] `/timings`: quanto cada plugin gasta por tick, evento por evento, e aviso quando um deles segura o servidor
- [x] Métricas: `/tps`, `/metrics`, arquivo com uma linha por segundo, avisos de tick lento com o motivo
- [x] Teste de carga com bots que jogam como gente, com ping e perdas (`tools/run_crowd.sh`)
- [ ] Ticks lentos (até 0,4 s) enquanto uma multidão entra num servidor já cheio (visto com 2.500 bots, 150 por segundo)
- [ ] Uma thread de jogo por mundo (só se um servidor precisar de mais do que um núcleo aguenta)

## Anti-cheat
- [x] Movimento: voo, velocidade, empurrão ignorado, atravessar blocos, timer, comer correndo
- [x] Combate: alcance, tamanho do corpo e mira medidos na tela de quem bateu, aura, mira automática, autoclicker (sem limite de cliques por segundo)
- [x] Blocos: scaffold, quebrar rápido, nuker, alcance
- [x] Pacotes: valores impossíveis, andar com janela aberta, lag de propósito
- [x] Provas no log, `/ac <jogador>`, evento para plugins
- [ ] Avisos falsos com o servidor no limite (27 de 2.500 bots; nenhum com 1.000)
- [ ] Rever os limites com partidas de verdade

## Plugins e mods
- [x] Rust compilado para WebAssembly, isolado: um plugin com defeito é desligado e o servidor continua
- [x] `/reload` e `/plugin` sem reiniciar; desligar um plugin limpa comandos, eventos, tarefas, menus e formulários
- [x] API: jogadores, mundos, blocos, itens, inventários, entidades, NPCs, skins, comandos, permissões, tarefas, eventos canceláveis e alteráveis
- [x] Menus sem baú no mundo, formulários, placar, bossbar, títulos
- [x] Arquivos por plugin, MySQL, HTTP, conversa entre plugins, pacotes crus
- [x] Regras por mundo (PvP, fome, queda, explosões, drops...)
- [x] Itens, blocos e mobs novos por arquivo JSON (`mods/`)
- [x] Exemplos: BedWars, Practice, Rankup, Lobby e menus
- [x] Documentação em português e inglês
- [ ] Prioridade entre plugins no mesmo evento
- [ ] Formulários novos do Bedrock (DDUI)

## Administração
- [x] Permissões com grupos e herança, operadores, whitelist, ban por nome e IP
- [x] Backup automático e `/backup`
- [x] Desligar com `stop`, Ctrl+C ou `kill` salva tudo
- [x] `occator check-maps`: confere os mapas antes de abrir
- [~] Seletores `@s`, `@p`, `@a`, `@r` · falta `@e`
- [x] Painel no terminal: jogadores, plugins e mundos em abas, histórico, rolagem com o mouse e autocompletar; console simples com `--simples`
- [ ] RCON ou painel web

## Mundos
- [x] Mundo novo com o servidor ligado: pasta, `.mcworld` ou `.zip` solto em `worlds/` aparece no `/world` sem reiniciar
- [x] LevelDB do Minecraft: abrir, criar, copiar, resetar, descarregar; mapas de versões antigas convertidos
- [x] Geração: plano, vazio, relevo próprio e geração da Java Edition em Rust (com datapacks, estruturas, Nether e End; os dados da Mojang não vêm no repositório)
- [x] Trocar de mundo e de dimensão, dia e noite, clima, raios
- [~] Luz · hoje é uma estimativa
- [ ] Ticks agendados salvos no mundo

---

## Survival vanilla (desligado, sem pressa)

Decisão de 22/12/2026: o tempo vai para a base e para os plugins. O que já existe continua funcionando com `survival=on`.

- [x] Vida, fome, armadura, efeitos, morte e renascimento, combate, escudo, totem
- [x] Inventário, receitas, fornalhas, bigorna, rebolo, mesa de encantamento, ferraria, tear, cartografia, poções, beacon, baú do fim
- [x] Arco, besta, tridente, pérola, fogos, élitro, vara de pesca, baldes (também com peixes)
- [x] Água e lava, areia caindo, agricultura, árvores, camas
- [x] Redstone: pó, tochas, repetidor, comparador, observador, pistões, funil, dispensador
- [x] Todos os mobs do pacote vanilla, com IA lida dos arquivos deles; criação, domar, trocas, montaria
- [~] Encantamentos · faltam Espinhos e Aspecto Flamejante entre jogadores
- [~] Poção persistente · hoje age como uma arremessável fraca, sem a nuvem
- [~] Pistões · blocos de slime e mel não grudam
- [ ] Experiência da fornalha
- [ ] Fogo que se espalha, folhas que caem, gelo que derrete, neve que acumula
- [ ] Aldeias vivas: reputação, patrulhas, invasões
- [ ] Mobs salvos no formato do Minecraft (hoje em `mobs.json`)
