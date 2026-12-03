# Ajustes do Occator

Datapack carregado por último, depois de `vanilla/` e `packs/`: os arquivos aqui substituem os
dos packs.

- `tectonic/.../__constants/ocean_offset.json`: -0.65 em vez do -0.8 do Tectonic. Dá ~33% de
  oceano, como o Terralith sozinho, em vez de ~40%. Muda o terreno: chunks novos de mundos já
  criados ficam com emenda.
- `terralith/.../placed_feature/...`: vegetação do Terralith mais rala, bioma por bioma. Gerado
  por `tools/worldgen/occator_overrides.py` (rode de novo ao atualizar o Terralith): floresta
  escura com ~23 tentativas de árvore em vez de 155, outras árvores ×0,3, mato e flores ×0,5.
- `occator/worldgen/carver/*.json`: aberturas no chão, só no overworld (nunca debaixo do mar).
  `probability` é por chunk; medidas em blocos.
  - `occator:cave_mouth`: funis da superfície até as cavernas. `radius`, `depth`, `throat`
    (largura da garganta, fração do raio), `tilt` (inclinação), `wobble` (paredes onduladas), `lip`
    (borda mais larga). Pequena ~1/125 chunks … titânica (raio 80–105) ~1/25000.
  - `occator:crater`: crateras de meteoro: bacia (`depth` = fração do raio), borda levantada,
    pedras arremessadas em volta, chão chamuscado (blackstone, basalto, tufo, magma, obsidiana) e
    um poço no meio (`shaft`) até as cavernas. Até raio 110 (~220 de diâmetro).
  - `occator:sinkhole`: poço até uma caverna gigante (`cavern_radius`, `cavern_height`) com um
    bioma de caverna (`biomes`, sorteado) que traz a própria vegetação; chão de musgo, lago e luz
    (shroomlight/glowstone) no teto.
