# Rust renders against Compose

Rendered by `m0-compare` with Skia's CPU backend on both sides. A scene passes when at most 0.1 % of its pixels differ by more than 2.3 (CIEDE2000), the mean is at most 0.3, and no 8x8 block averages above 2.3.

245 of 245 scenes pass.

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
| sliders_dark | identical | 0 | 0 | 0 % | 0 |
| sliders_light | identical | 0 | 0 | 0 % | 0 |
| control_press_icon_0ms | pass | 0.0156 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_icon_16ms | pass | 0.0156 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_icon_50ms | pass | 0.0154 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_icon_100ms | pass | 0.0154 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_icon_150ms | pass | 0.0154 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_icon_280ms | pass | 0.0154 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_icon_450ms | pass | 0.0154 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_button_0ms | pass | 0.0156 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_button_16ms | pass | 0.0156 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_button_50ms | pass | 0.0125 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_button_100ms | pass | 0.0125 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_button_150ms | pass | 0.0125 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_button_280ms | pass | 0.0125 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_button_450ms | pass | 0.0125 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_prominent_0ms | pass | 0.0156 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_prominent_16ms | pass | 0.0156 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_prominent_50ms | pass | 0.0138 | 2.10 | 0.0000 % | 0.59 at 184,32 |
| control_press_prominent_100ms | pass | 0.0134 | 1.94 | 0.0000 % | 0.61 at 320,16 |
| control_press_prominent_150ms | pass | 0.0133 | 2.10 | 0.0000 % | 0.59 at 184,32 |
| control_press_prominent_280ms | pass | 0.0128 | 1.94 | 0.0000 % | 0.59 at 184,32 |
| control_press_prominent_450ms | pass | 0.0128 | 1.94 | 0.0000 % | 0.59 at 184,32 |
| control_press_chip_0ms | pass | 0.0156 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_chip_16ms | pass | 0.0156 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_chip_50ms | pass | 0.0146 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_chip_100ms | pass | 0.0146 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_chip_150ms | pass | 0.0146 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_chip_280ms | pass | 0.0146 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_chip_450ms | pass | 0.0146 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_chosen_chip_0ms | pass | 0.0156 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_chosen_chip_16ms | pass | 0.0156 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_chosen_chip_50ms | pass | 0.0156 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_chosen_chip_100ms | pass | 0.0156 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_chosen_chip_150ms | pass | 0.0156 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_chosen_chip_280ms | pass | 0.0156 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_chosen_chip_450ms | pass | 0.0156 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_hover_item_0ms | pass | 0.0156 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_hover_item_16ms | pass | 0.0156 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_hover_item_50ms | pass | 0.0156 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_hover_item_100ms | pass | 0.0156 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_hover_item_150ms | pass | 0.0156 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_hover_item_280ms | pass | 0.0156 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_hover_item_450ms | pass | 0.0156 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_click_item_0ms | pass | 0.0156 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_click_item_16ms | pass | 0.0156 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_click_item_50ms | pass | 0.0156 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_click_item_100ms | pass | 0.0156 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_click_item_150ms | pass | 0.0156 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_click_item_280ms | pass | 0.0156 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_click_item_450ms | pass | 0.0156 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_drag_slider_0ms | pass | 0.0156 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_drag_slider_16ms | pass | 0.0156 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_drag_slider_50ms | pass | 0.0156 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_drag_slider_100ms | pass | 0.0156 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_drag_slider_150ms | pass | 0.0156 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_drag_slider_280ms | pass | 0.0156 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_drag_slider_450ms | pass | 0.0156 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_hover_row_0ms | pass | 0.0156 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_hover_row_16ms | pass | 0.0156 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_hover_row_50ms | pass | 0.0156 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_hover_row_100ms | pass | 0.0156 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_hover_row_150ms | pass | 0.0156 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_hover_row_280ms | pass | 0.0156 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_hover_row_450ms | pass | 0.0156 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_row_0ms | pass | 0.0156 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_row_16ms | pass | 0.0156 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_row_50ms | pass | 0.0156 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_row_100ms | pass | 0.0156 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_row_150ms | pass | 0.0156 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_row_280ms | pass | 0.0156 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_row_450ms | pass | 0.0156 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_card_0ms | pass | 0.0156 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_card_16ms | pass | 0.0156 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_card_50ms | pass | 0.0156 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_card_100ms | pass | 0.0156 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_card_150ms | pass | 0.0156 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_card_280ms | pass | 0.0156 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| control_press_card_450ms | pass | 0.0156 | 2.19 | 0.0000 % | 0.70 at 312,96 |
| ripple_hover_16ms | identical | 0 | 0 | 0 % | 0 |
| ripple_hover_50ms | identical | 0 | 0 | 0 % | 0 |
| ripple_hover_100ms | identical | 0 | 0 | 0 % | 0 |
| ripple_hover_150ms | identical | 0 | 0 | 0 % | 0 |
| ripple_hover_280ms | identical | 0 | 0 | 0 % | 0 |
| ripple_hover_450ms | identical | 0 | 0 | 0 % | 0 |
| ripple_press_16ms | identical | 0 | 0 | 0 % | 0 |
| ripple_press_50ms | pass | 0.0574 | 1.40 | 0.0000 % | 0.50 at 176,32 |
| ripple_press_100ms | identical | 0 | 0 | 0 % | 0 |
| ripple_press_150ms | identical | 0 | 0 | 0 % | 0 |
| ripple_press_280ms | identical | 0 | 0 | 0 % | 0 |
| ripple_press_450ms | identical | 0 | 0 | 0 % | 0 |
| ripple_click_16ms | identical | 0 | 0 | 0 % | 0 |
| ripple_click_50ms | identical | 0 | 0 | 0 % | 0 |
| ripple_click_100ms | identical | 0 | 0 | 0 % | 0 |
| ripple_click_150ms | identical | 0 | 0 | 0 % | 0 |
| ripple_click_280ms | identical | 0 | 0 | 0 % | 0 |
| ripple_click_450ms | identical | 0 | 0 | 0 % | 0 |
| marquee_1s | identical | 0 | 0 | 0 % | 0 |
| marquee_3s | identical | 0 | 0 | 0 % | 0 |
| marquee_9s | identical | 0 | 0 | 0 % | 0 |
| marquee_14s | identical | 0 | 0 | 0 % | 0 |
| marquee_48s | identical | 0 | 0 | 0 % | 0 |
| window_panel_opens_16ms | pass | 0.0442 | 1.74 | 0.0000 % | 0.68 at 736,64 |
| window_panel_opens_50ms | pass | 0.0454 | 1.91 | 0.0000 % | 0.68 at 736,64 |
| window_panel_opens_100ms | pass | 0.0544 | 1.85 | 0.0000 % | 0.66 at 704,96 |
| window_panel_opens_150ms | pass | 0.0577 | 7.39 | 0.0014 % | 0.66 at 704,96 |
| window_panel_opens_280ms | pass | 0.0586 | 1.97 | 0.0000 % | 0.66 at 704,96 |
| window_panel_opens_450ms | pass | 0.0586 | 1.97 | 0.0000 % | 0.66 at 704,96 |
| window_panel_closes_16ms | pass | 0.0591 | 1.97 | 0.0000 % | 0.67 at 728,72 |
| window_panel_closes_50ms | pass | 0.0503 | 1.88 | 0.0000 % | 0.68 at 712,88 |
| window_panel_closes_100ms | pass | 0.0439 | 1.78 | 0.0000 % | 0.68 at 528,96 |
| window_panel_closes_150ms | pass | 0.0445 | 11.66 | 0.0016 % | 0.69 at 968,520 |
| window_panel_closes_280ms | pass | 0.0442 | 1.74 | 0.0000 % | 0.68 at 736,64 |
| window_panel_closes_450ms | pass | 0.0441 | 1.82 | 0.0000 % | 0.68 at 736,64 |
| window_page_16ms | pass | 0.0441 | 1.82 | 0.0000 % | 0.68 at 736,64 |
| window_page_50ms | pass | 0.0438 | 1.95 | 0.0000 % | 0.67 at 736,64 |
| window_page_100ms | pass | 0.0445 | 2.42 | 0.0002 % | 0.62 at 176,552 |
| window_page_150ms | pass | 0.0567 | 1.93 | 0.0000 % | 0.70 at 688,112 |
| window_page_280ms | pass | 0.0645 | 1.81 | 0.0000 % | 0.67 at 920,24 |
| window_page_450ms | pass | 0.0648 | 1.80 | 0.0000 % | 0.68 at 736,64 |
| page_equalizer | pass | 0.0193 | 1.65 | 0.0000 % | 0.56 at 208,888 |
| page_local_files | pass | 0.0075 | 1.92 | 0.0000 % | 0.73 at 48,0 |
| page_local_files_none | pass | 0.0055 | 1.78 | 0.0000 % | 0.61 at 216,40 |
| page_liked | pass | 0.0079 | 1.92 | 0.0000 % | 0.73 at 48,0 |
| page_saved_none | identical | 0 | 0 | 0 % | 0 |
| page_storage | pass | 0.0109 | 8.29 | 0.0021 % | 0.52 at 88,184 |
| page_storage_none | pass | 0.0097 | 1.74 | 0.0000 % | 0.51 at 288,144 |
| page_notices | pass | 0.0084 | 1.43 | 0.0000 % | 0.47 at 272,160 |
| page_import_idle | pass | 0.0129 | 1.56 | 0.0000 % | 0.54 at 272,128 |
| page_import_not_a_link | pass | 0.0119 | 1.48 | 0.0000 % | 0.54 at 272,128 |
| page_import_detected | pass | 0.0596 | 2.80 | 0.0020 % | 1.08 at 136,272 |
| page_import_duplicate | pass | 0.0426 | 2.95 | 0.0030 % | 0.89 at 224,216 |
| page_import_running | pass | 0.0006 | 21.20 | 0.0040 % | 1.26 at 360,136 |
| page_import_done | pass | 0.0104 | 1.52 | 0.0000 % | 0.61 at 8,184 |
| page_import_song | pass | 0.0141 | 1.52 | 0.0000 % | 0.61 at 8,184 |
| page_import_failed | pass | 0.0116 | 1.71 | 0.0000 % | 0.65 at 272,128 |
| page_unreleased | pass | 0.0040 | 1.69 | 0.0000 % | 0.57 at 568,168 |
| page_unreleased_albums | pass | 0.0226 | 2.63 | 0.0057 % | 2.21 at 488,152 |
| page_unreleased_open | pass | 0.0166 | 2.63 | 0.0044 % | 2.21 at 488,152 |
| page_unreleased_songs | pass | 0.0149 | 2.68 | 0.0079 % | 2.24 at 488,160 |
| page_settings | pass | 0.0112 | 2.79 | 0.0003 % | 1.24 at 680,1528 |
| page_welcome | pass | 0.0464 | 2.56 | 0.0009 % | 0.76 at 320,120 |
| page_welcome_theme | pass | 0.0447 | 2.41 | 0.0003 % | 0.76 at 320,120 |
| page_welcome_extras | pass | 0.0717 | 1.82 | 0.0000 % | 0.76 at 392,48 |
| page_sign_in_spotify | pass | 0.0102 | 1.53 | 0.0000 % | 0.58 at 344,232 |
| page_sign_in_refused | pass | 0.0196 | 2.20 | 0.0000 % | 0.73 at 96,344 |
| page_sync | pass | 0.0243 | 2.03 | 0.0000 % | 0.83 at 80,360 |
| page_sync_scrolled | pass | 0.0470 | 2.68 | 0.0013 % | 0.89 at 136,304 |
| page_sync_none | pass | 0.0096 | 1.80 | 0.0000 % | 0.53 at 328,400 |
| page_sync_name | pass | 0.0171 | 1.69 | 0.0000 % | 0.53 at 232,680 |
| page_pair | pass | 0.0075 | 1.70 | 0.0000 % | 0.49 at 200,600 |
| page_pair_failed | pass | 0.0066 | 1.70 | 0.0000 % | 0.50 at 168,632 |
| page_wrapped_00 | pass | 0.0061 | 3.66 | 0.0130 % | 0.49 at 240,128 |
| page_wrapped_01 | identical | 0 | 0 | 0 % | 0 |
| page_wrapped_02 | pass | 0.0089 | 3.93 | 0.0191 % | 0.57 at 280,152 |
| page_wrapped_03 | identical | 0 | 0 | 0 % | 0 |
| page_wrapped_04 | pass | 0.0102 | 3.07 | 0.0673 % | 0.47 at 232,368 |
| page_wrapped_05 | identical | 0 | 0 | 0 % | 0 |
| page_wrapped_06 | pass | 0.0088 | 4.26 | 0.0208 % | 0.56 at 272,160 |
| page_wrapped_07 | identical | 0 | 0 | 0 % | 0 |
| page_wrapped_08 | pass | 0.0002 | 0.58 | 0.0000 % | 0.04 at 24,472 |
| page_wrapped_09 | identical | 0 | 0 | 0 % | 0 |
| page_wrapped_10 | identical | 0 | 0 | 0 % | 0 |
| page_wrapped_11 | pass | 0.0035 | 3.80 | 0.0095 % | 0.46 at 32,88 |
| page_wrapped_12 | identical | 0 | 0 | 0 % | 0 |
| page_wrapped_large | pass | 0.0082 | 4.26 | 0.0122 % | 0.52 at 472,672 |
| page_wrapped_story | pass | 0.0022 | 3.73 | 0.0045 % | 0.51 at 216,96 |
| page_stats | pass | 0.0089 | 1.89 | 0.0000 % | 0.72 at 56,1792 |
| page_stats_none | pass | 0.0014 | 1.77 | 0.0000 % | 0.49 at 184,88 |
| page_wrapped_banner | pass | 0.0852 | 1.91 | 0.0000 % | 0.73 at 384,16 |
| m0_full_dark_scroll0 | pass | 0.0000 | 0.27 | 0.0000 % | 0.02 at 160,744 |
| m0_full_dark_scroll130 | pass | 0.0000 | 0.27 | 0.0000 % | 0.02 at 160,744 |
| m0_full_dark_scroll1777 | pass | 0.0000 | 0.27 | 0.0000 % | 0.02 at 160,744 |
| m0_full_light_scroll130 | pass | 0.0000 | 0.40 | 0.0000 % | 0.03 at 1808,1000 |
| m0_reduced_dark_scroll130 | pass | 0.0000 | 0.42 | 0.0000 % | 0.02 at 104,936 |
| m0_off_dark_scroll130 | pass | 0.0378 | 1.73 | 0.0000 % | 0.86 at 944,1016 |
| lyrics_words_0 | identical | 0 | 0 | 0 % | 0 |
| lyrics_words_3000 | pass | 0.0640 | 4.56 | 0.0006 % | 0.38 at 128,200 |
| lyrics_words_4000 | pass | 0.0637 | 7.85 | 0.0003 % | 0.38 at 128,200 |
| lyrics_words_5000 | pass | 0.0644 | 7.85 | 0.0003 % | 0.71 at 232,96 |
| lyrics_words_5700 | pass | 0.0672 | 0.64 | 0.0000 % | 0.38 at 128,104 |
| lyrics_words_7650 | pass | 0.0530 | 0.95 | 0.0000 % | 0.38 at 208,96 |
| lyrics_words_10000 | pass | 0.0537 | 3.23 | 0.0003 % | 0.36 at 296,392 |
| lyrics_words_14000 | pass | 0.0585 | 0.64 | 0.0000 % | 0.37 at 296,288 |
| lyrics_words_19000 | pass | 0.0634 | 1.13 | 0.0000 % | 0.41 at 152,136 |
| lyrics_duet | pass | 0.0445 | 0.59 | 0.0000 % | 0.35 at 72,432 |
| lyrics_plain | pass | 0.0044 | 0.81 | 0.0000 % | 0.21 at 56,304 |
| lyrics_still | pass | 0.0627 | 7.85 | 0.0003 % | 0.38 at 128,200 |
| lyrics_off | pass | 0.0257 | 7.85 | 0.0003 % | 0.32 at 304,472 |
| lyrics_none | identical | 0 | 0 | 0 % | 0 |
| lyrics_looking_0ms | identical | 0 | 0 | 0 % | 0 |
| lyrics_looking_320ms | identical | 0 | 0 | 0 % | 0 |
| lyrics_looking_960ms | identical | 0 | 0 | 0 % | 0 |
| lyrics_next_16ms | pass | 0.1172 | 0.86 | 0.0000 % | 0.67 at 248,200 |
| lyrics_next_50ms | pass | 0.1314 | 0.93 | 0.0000 % | 0.71 at 304,288 |
| lyrics_next_100ms | pass | 0.1283 | 0.88 | 0.0000 % | 0.67 at 184,184 |
| lyrics_next_150ms | pass | 0.1232 | 0.89 | 0.0000 % | 0.73 at 184,160 |
| lyrics_next_280ms | pass | 0.1099 | 1.00 | 0.0000 % | 0.69 at 72,200 |
| lyrics_next_450ms | pass | 0.0949 | 3.22 | 0.0003 % | 0.65 at 256,160 |
| lyrics_next_650ms | pass | 0.0462 | 3.22 | 0.0003 % | 0.43 at 88,64 |
| lyrics_gap_16ms | pass | 0.0815 | 0.87 | 0.0000 % | 0.65 at 296,400 |
| lyrics_gap_50ms | pass | 0.1107 | 0.93 | 0.0000 % | 0.65 at 272,304 |
| lyrics_gap_100ms | pass | 0.1273 | 0.85 | 0.0000 % | 0.69 at 264,48 |
| lyrics_gap_150ms | pass | 0.1200 | 2.21 | 0.0000 % | 0.86 at 32,168 |
| lyrics_gap_280ms | pass | 0.1050 | 3.02 | 0.0016 % | 0.64 at 72,376 |
| lyrics_gap_450ms | pass | 0.1182 | 0.85 | 0.0000 % | 0.69 at 136,120 |
| lyrics_gap_650ms | pass | 0.0566 | 0.64 | 0.0000 % | 0.38 at 72,216 |
| lyrics_back_16ms | pass | 0.1186 | 1.17 | 0.0000 % | 0.69 at 176,464 |
| lyrics_back_50ms | pass | 0.1286 | 0.88 | 0.0000 % | 0.63 at 56,464 |
| lyrics_back_100ms | pass | 0.1240 | 0.93 | 0.0000 % | 0.69 at 176,456 |
| lyrics_back_150ms | pass | 0.1098 | 2.22 | 0.0000 % | 0.66 at 136,320 |
| lyrics_back_280ms | pass | 0.0938 | 0.93 | 0.0000 % | 0.80 at 304,112 |
| lyrics_back_450ms | pass | 0.0811 | 0.84 | 0.0000 % | 0.68 at 152,128 |
| lyrics_back_650ms | pass | 0.0402 | 0.84 | 0.0000 % | 0.37 at 144,120 |
| lyrics_far_16ms | pass | 0.1230 | 0.86 | 0.0000 % | 0.61 at 288,368 |
| lyrics_far_50ms | pass | 0.1325 | 1.14 | 0.0000 % | 0.59 at 48,192 |
| lyrics_far_100ms | pass | 0.1328 | 0.86 | 0.0000 % | 0.61 at 200,704 |
| lyrics_far_150ms | pass | 0.0883 | 0.83 | 0.0000 % | 0.63 at 224,312 |
| lyrics_far_280ms | pass | 0.0501 | 0.83 | 0.0000 % | 0.63 at 32,296 |
| lyrics_far_450ms | pass | 0.0142 | 0.84 | 0.0000 % | 0.37 at 80,64 |
| lyrics_far_650ms | pass | 0.0142 | 0.84 | 0.0000 % | 0.37 at 80,64 |
