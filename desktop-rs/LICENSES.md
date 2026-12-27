# Third-party code and data

The Rust desktop app is AGPL-3.0-or-later, like the rest of blossom. It contains or links:

| what | where | licence |
|---|---|---|
| Liquid glass shaders from [Kyant0's backdrop](https://github.com/Kyant0/AndroidLiquidGlass) 2.0.1, © 2025 Kyant | `crates/blossom-ui/src/shaders/`, notices kept in each file | Apache-2.0 |
| Animation maths from [Compose](https://github.com/JetBrains/compose-multiplatform-core) animation-core 1.12, © The Android Open Source Project | `crates/blossom-ui/src/motion.rs` | Apache-2.0 |
| Material icons path data, © Google | `crates/blossom-ui/src/icons.rs` | Apache-2.0 |
| Inter, © The Inter Project Authors | `core/designsystem/src/commonMain/composeResources/font/` | OFL-1.1 |
| YouTube Music client and parser from [BitChord](https://github.com/kushagrasinghx/BitChord) 1.9.1 | `crates/sources/src/ytm/` | GPL-3.0 |
| Player request and format choice from [InnerTubeX](https://github.com/MetrolistGroup/innertubex) 0.12.0 | `crates/sources/src/ytm/streams.rs` | GPL-3.0 |
| Skia, © Google, through rust-skia | linked | BSD-3-Clause, MIT |
| ICU data, © Unicode, Inc. | linked with Skia | Unicode-3.0 |
| libopus, © Xiph.Org and contributors, through opusic-sys | linked | BSD-3-Clause |
| SQLite (public domain), through rusqlite | linked | MIT (rusqlite) |
| Time zone database (public domain), through jiff | linked on Windows | Unlicense or MIT (jiff) |
| Symphonia, © Philip Deljanov | linked | MPL-2.0 |

`cargo tree --workspace --prefix none --format "{p} {l}"` lists every crate with its licence.
