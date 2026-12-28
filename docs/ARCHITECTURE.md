# Arquitetura

## Crates

```
ceres-server ──► ceres-net ──► ceres-protocol ──► ceres-codec
     │                                ▲
     └──────► ceres-world ────────────┘
```

| Crate | Responsabilidade |
|---|---|
| `ceres-codec` | `W`/`R` (buffers com varints, LE/BE) e NBT nos três formatos: big-endian (arquivos de dados), little-endian (mundo) e rede (varints). |
| `ceres-protocol` | Constantes do protocolo, codec de batch (deflate + prefixo de algoritmo) e os construtores de pacotes, separados por fase em `packets/`. A ordem dos campos segue o `bedrock-protocol` do Altay. |
| `ceres-net` | A trait `Transport` e suas implementações: `raknet/` (UDP) e `nethernet/` (WebRTC, com sinalização HTTP em TCP na mesma porta). |
| `ceres-world` | `data/`: registros vanilla carregados uma vez (paleta de blocos, estados/orientação, itens, pilha máxima, biomas, voxel shapes); pacotes estáticos já pré-codificados. `world/`: mundos LevelDB, block entities (`0x31`), `level.dat`, criação de mundos planos/void e multiworld. |
| `ceres-worldgen` | Geração de mundo da Java Edition em Rust, guiada por datapacks. |
| `ceres-plugin` | A API que os plugins usam (Rust compilado para WebAssembly). |
| `ceres-server` | Binário `occator`: configuração, loop principal, sessões, inventário real + equipamentos, entidades de item, combate/vida/respawn, blocos/placas, comandos e moderação. |

## Rede

Os dois transportes entregam eventos iguais para o jogo (`NetEvent::Connected / Packet / Disconnected`). A camada de jogo nunca sabe por onde o jogador entrou.

- **RakNet** (`ceres-net/src/raknet`): handshake offline, frames confiáveis/ordenados, fragmentação, ACK/NACK e reenvio. Pacotes do jogo vão atrás do byte `0xFE`.
- **NetherNet** (`ceres-net/src/nethernet`):
  1. `GET /v1/join` em TCP devolve o status JSON (lista de servidores).
  2. `POST /v1/join/{networkId}` recebe a oferta SDP e devolve a resposta. A resposta leva `a=identity`, um JWS ES384 sobre os fingerprints DTLS; sem ele o cliente recusa ("você não foi convidado").
  3. ICE + DTLS + SCTP via crate `webrtc`. O jogo usa o canal `ReliableDataChannel`. Cada mensagem tem 1 byte com o número de segmentos que ainda faltam; o payload remontado é o mesmo batch do RakNet, sem o `0xFE`.

## Mundos

- Formato LevelDB do Bedrock (compressão zlib id 2 / raw deflate id 4), lido com `rusty-leveldb`.
- Os subchunks são convertidos para o formato de rede sem decodificar os blocos: as palavras compactadas são copiadas e só a paleta é traduzida (estado NBT → id de rede com hash, vindo do `block_palette.nbt`).
- O batch comprimido de cada `LevelChunk` fica em cache por mundo e é compartilhado entre jogadores; o cache é limpo quando ninguém está perto.
- Mundos planos: chunks que não existem no disco usam o chunk do spawn como molde.

## Threads

| Thread | O que faz |
|---|---|
| jogo | A única que mexe no jogo: lê os eventos dos transportes, processa pacotes (tira a criptografia e a compressão), roda o tick a cada 50 ms, roda os plugins e decide quem recebe o quê. |
| `raknet-in` | Lê o socket e põe os pacotes em ordem. |
| `raknet-out-N` | Metade dos processadores (1 a 8). Cada sessão pertence a uma: escreve os pacotes para a versão do jogador (`compat`), comprime, criptografa, envia, confirma e repete. |
| `nethernet` | Runtime tokio do WebRTC e da sinalização HTTP/HTTPS. |
| `logins` | Confere tokens, assinaturas, skin e chave da criptografia (`server/login.rs`). |
| `world-files` | Uma por mundo aberto: lê, cria e grava chunks (`ceres-world/src/world/store.rs`). |
| `files` | Grava jogadores, mobs e mapas, sempre num nome temporário primeiro (`server/disk.rs`). |
| `worldgen-*` | Geração de mundo da Java Edition. |

O jogo entrega o que há para um jogador como um trabalho (`Mail`) e segue; quem espera por disco, compressão ou rede nunca é o tick.

## Quem recebe cada pacote

- `server/audience.rs`: o que é de um jogador vai para quem tem ele na tela; o que acontece num lugar vai para quem tem o chunk.
- `server/things.rs`: itens no chão, orbes, flechas e outras coisas pequenas só existem para quem está perto.
- `ceres-protocol/src/batch.rs`: um pacote que vai para muitos é escrito uma vez e compartilhado; o lote comprimido também, quando é o mesmo.

## Anti-cheat

`server/anticheat/`: `movement` (física pura), `screen` (onde cada corpo estava na tela de quem bateu, refeito pelas confirmações do cliente), `hits`, `aim`, `clicks`, `hands`, `inputs`. O tempo é contado em ticks do cliente. O que cada verificação faz está no site, em `site/src/pt/anticheat.html`.

## Medir

`server/metrics.rs` (`/tps`, `/metrics`, `metrics=on`) mede onde as coisas acontecem; `prof.rs` separa as partes do tick. O teste de carga é `crates/ceres-net/examples/crowd`, rodado por `tools/run_crowd.sh`; `tools/protocol_check.py` confere os pacotes gravados por ele contra a documentação de protocolo da Mojang.

## Planejado

- Uma thread de jogo por mundo, se um servidor precisar de mais do que um núcleo aguenta.
- O resto está em [ROADMAP.md](ROADMAP.md).
