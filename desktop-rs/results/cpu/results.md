# Rust renders against Compose

Rendered by `m0-compare` with Skia's CPU backend on both sides. A scene passes when at most 0.1 % of its pixels differ by more than 2.3 (CIEDE2000), the mean is at most 0.3, and no 8x8 block averages above 2.3.

30 of 30 scenes pass.

| scene | result | mean | max | past 2.3 | worst block |
|---|---|---|---|---|---|
| glass_off_dark | pass | 0.1339 | 1.17 | 0.0000 % | 0.82 at 712,56 |
| glass_reduced_dark | identical | 0 | 0 | 0 % | 0 |
| glass_full_dark | identical | 0 | 0 | 0 % | 0 |
| glass_off_light | pass | 0.1190 | 1.06 | 0.0000 % | 0.70 at 592,248 |
| glass_reduced_light | identical | 0 | 0 | 0 % | 0 |
| glass_full_light | identical | 0 | 0 | 0 % | 0 |
| background_dark_0ms | identical | 0 | 0 | 0 % | 0 |
| background_dark_48ms | identical | 0 | 0 | 0 % | 0 |
| background_dark_96ms | identical | 0 | 0 | 0 % | 0 |
| background_dark_144ms | identical | 0 | 0 | 0 % | 0 |
| background_dark_288ms | identical | 0 | 0 | 0 % | 0 |
| background_dark_448ms | identical | 0 | 0 | 0 % | 0 |
| background_dark_5008ms | identical | 0 | 0 | 0 % | 0 |
| background_dark_12336ms | identical | 0 | 0 | 0 % | 0 |
| background_dark_19984ms | identical | 0 | 0 | 0 % | 0 |
| background_light_0ms | identical | 0 | 0 | 0 % | 0 |
| background_light_48ms | identical | 0 | 0 | 0 % | 0 |
| background_light_96ms | identical | 0 | 0 | 0 % | 0 |
| background_light_144ms | identical | 0 | 0 | 0 % | 0 |
| background_light_288ms | identical | 0 | 0 | 0 % | 0 |
| background_light_448ms | identical | 0 | 0 | 0 % | 0 |
| background_light_5008ms | identical | 0 | 0 | 0 % | 0 |
| background_light_12336ms | identical | 0 | 0 | 0 % | 0 |
| background_light_19984ms | identical | 0 | 0 | 0 % | 0 |
| m0_full_dark_scroll0 | pass | 0.0013 | 37.30 | 0.0072 % | 1.65 at 64,296 |
| m0_full_dark_scroll130 | pass | 0.0015 | 37.30 | 0.0090 % | 1.65 at 64,296 |
| m0_full_dark_scroll1777 | pass | 0.0015 | 37.30 | 0.0090 % | 1.65 at 64,296 |
| m0_full_light_scroll130 | pass | 0.0004 | 16.08 | 0.0044 % | 0.61 at 64,296 |
| m0_reduced_dark_scroll130 | pass | 0.0015 | 38.50 | 0.0090 % | 1.71 at 64,296 |
| m0_off_dark_scroll130 | pass | 0.0393 | 41.61 | 0.0090 % | 2.03 at 64,296 |
