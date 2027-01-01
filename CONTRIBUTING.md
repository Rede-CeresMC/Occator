# Contributing

Thank you for helping. Problems and ideas are welcome in [issues](https://github.com/Rede-CeresMC/Occator/issues), in English or Portuguese.

## Telling about a problem

Say the version (the first line of the server, or `occator --version`), the system, the version of Minecraft, what you did and what happened. The end of `server.log` helps; take names and addresses out of it first.

A way to crash the server, duplicate items or get around a permission goes in private: [SECURITY.md](SECURITY.md).

## Changing the code

1. Open an issue before something big, so nobody works twice.
2. `cargo build --release`, and then the tests of the part you touched. Everything: `bash tools/run_tests_parallel.sh` (Linux, Python 3).
3. A fix comes with a test that fails without it.
4. One subject in each pull request, with a message that says what changes for who plays or runs a server.

### What the code asks for

- **Nothing slow on the tick.** Files, network and big calculations go to another thread; what has to be done for everybody is spread over several ticks. [docs/OTIMIZACAO.md](docs/OTIMIZACAO.md) has the measures (in Portuguese).
- **Nothing a player sends is trusted:** numbers out of range, packets out of order, texts of any size.
- **New functions of the plugin API** come with their page in `site/src/en` and `site/src/pt`.
- **Nothing of Mojang's in the repository:** no textures, sounds, fonts or data that is not in bedrock-data.

Where things are: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md). By contributing you agree that your work is under the [GPL-3.0](LICENSE).

## Plugins

Plugins do not need to come here: they have a [page of their own](https://rede-ceresmc.github.io/Occator/en/publish.html).
