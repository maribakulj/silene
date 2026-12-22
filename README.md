# Silene

Silene publie le catalogue d'une bibliothèque, d'un service d'archives, d'un musée, d'une galerie ou d'une photothèque : une recherche en ligne, une API et les formats que les portails moissonnent (OAI-PMH, LIDO, Linked Art, EAD, IIIF). Il lit le logiciel que l'établissement utilise déjà, sans jamais y écrire, et ne publie que les champs approuvés.

En construction : aucune version n'est publiée. L'installation est décrite dans [docs/installer.md](docs/installer.md). L'état de chaque lot est dans [docs/avancement.md](docs/avancement.md), le but dans [docs/plan.md](docs/plan.md).

## Développer

Rust suffit ; `rustup` prend la version de `rust-toolchain.toml`.

```bash
cargo test --workspace
```

```bash
cargo run -p silene
```

Licence Apache-2.0. Les données et tables de tiers sont listées dans [NOTICE](NOTICE).
