# Rankup

Servidor de rankup feito só com a API de plugins do Occator.

- Uma **mina** por rank, feita pelo plugin; enche de novo quando 60% foi minerado ou depois de 5 minutos.
- O que é minerado vai direto para o inventário, ou é vendido na hora com a venda automática.
- **Picareta** própria que melhora com moedas (Eficiência e Fortuna).
- **Vender**: tudo de uma vez ou por uma caixa onde o jogador coloca os itens; o que não tem preço volta.
- **Cofre** de 27 espaços, salvo a cada mudança.
- **Terrenos** protegidos, com amigos e uma borda que só quem está dentro vê.
- Economia aberta aos outros plugins: `call_plugin("Rankup", "moedas", json!({"player": nome, "add": 100}))` e `"rank"`; ao subir de rank o plugin emite `rankup`.

## Instalar

Copie esta pasta para `plugins/Rankup`. Ranks, minas, preços e tamanho dos terrenos ficam em `plugin_data/Rankup/config.json`.

## Comandos

`/mina [número]`, `/rankup`, `/vender [tudo | bau]`, `/picareta`, `/cofre`, `/terreno [amigo | remover | visitar <jogador>]`,
`/lobby`, `/moedas`, `/pagar <jogador> <valor>`, `/ricos`.

## Testar

`tools/run_rankup.sh` faz dois bots passarem por tudo.
