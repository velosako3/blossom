# Rust renders against Compose

Rendered by `m0-compare` with Skia's CPU backend on both sides. A scene passes when at most 0.1 % of its pixels differ by more than 2.3 (CIEDE2000), the mean is at most 0.3, and no 8x8 block averages above 2.3.

107 of 107 scenes pass.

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
| control_press_icon_0ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_icon_16ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_icon_50ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_icon_100ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_icon_150ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_icon_280ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_icon_450ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_button_0ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_button_16ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_button_50ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_button_100ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_button_150ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_button_280ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_button_450ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_prominent_0ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_prominent_16ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_prominent_50ms | pass | 0.0093 | 2.10 | 0.0000 % | 0.59 at 248,48 |
| control_press_prominent_100ms | pass | 0.0090 | 1.70 | 0.0000 % | 0.61 at 320,16 |
| control_press_prominent_150ms | pass | 0.0088 | 2.10 | 0.0000 % | 0.58 at 320,16 |
| control_press_prominent_280ms | pass | 0.0084 | 1.54 | 0.0000 % | 0.56 at 328,80 |
| control_press_prominent_450ms | pass | 0.0084 | 1.54 | 0.0000 % | 0.56 at 328,80 |
| control_press_chip_0ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_chip_16ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_chip_50ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_chip_100ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_chip_150ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_chip_280ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_chip_450ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_chosen_chip_0ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_chosen_chip_16ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_chosen_chip_50ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_chosen_chip_100ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_chosen_chip_150ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_chosen_chip_280ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_chosen_chip_450ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_hover_item_0ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_hover_item_16ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_hover_item_50ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_hover_item_100ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_hover_item_150ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_hover_item_280ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_hover_item_450ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_click_item_0ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_click_item_16ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_click_item_50ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_click_item_100ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_click_item_150ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_click_item_280ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_click_item_450ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_drag_slider_0ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_drag_slider_16ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_drag_slider_50ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_drag_slider_100ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_drag_slider_150ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_drag_slider_280ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_drag_slider_450ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_hover_row_0ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_hover_row_16ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_hover_row_50ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_hover_row_100ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_hover_row_150ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_hover_row_280ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_hover_row_450ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_row_0ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_row_16ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_row_50ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_row_100ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_row_150ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_row_280ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_row_450ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_card_0ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_card_16ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_card_50ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_card_100ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_card_150ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_card_280ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_card_450ms | pass | 0.0112 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| m0_full_dark_scroll0 | identical | 0 | 0 | 0 % | 0 |
| m0_full_dark_scroll130 | identical | 0 | 0 | 0 % | 0 |
| m0_full_dark_scroll1777 | identical | 0 | 0 | 0 % | 0 |
| m0_full_light_scroll130 | identical | 0 | 0 | 0 % | 0 |
| m0_reduced_dark_scroll130 | identical | 0 | 0 | 0 % | 0 |
| m0_off_dark_scroll130 | pass | 0.0378 | 1.73 | 0.0000 % | 0.86 at 944,1016 |
