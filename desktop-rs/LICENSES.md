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
| ANGLE, © The ANGLE Project Authors, built by [Avalonia](https://github.com/AvaloniaUI/angle) | next to the program on Windows, with its licence | BSD-3-Clause |
| ICU data, © Unicode, Inc. | linked with Skia | Unicode-3.0 |
| libopus, © Xiph.Org and contributors, through opusic-sys | linked | BSD-3-Clause |
| SQLite (public domain), through rusqlite | linked | MIT (rusqlite) |
| Time zone database (public domain), through jiff | linked on Windows | Unlicense or MIT (jiff) |
| Symphonia, © Philip Deljanov | linked | MPL-2.0 |
| The equalizer's bands, presets and filters from [VLC](https://www.videolan.org/vlc) | `crates/player/src/` | LGPL-2.1-or-later |

The app shows this list under Settings → Open-source licenses, together with every crate it is linked with: `crates/shell/data/licenses.txt`, which `scripts/licenses.sh` writes.
