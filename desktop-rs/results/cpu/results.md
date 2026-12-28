# Rust renders against Compose

Rendered by `m0-compare` with Skia's CPU backend on both sides. A scene passes when at most 0.1 % of its pixels differ by more than 2.3 (CIEDE2000), the mean is at most 0.3, and no 8x8 block averages above 2.3.

245 of 245 scenes pass.

| scene | result | mean | max | past 2.3 | worst block |
|---|---|---|---|---|---|
| glass_off_dark | pass | 0.1339 | 1.17 | 0.0000 % | 0.82 at 712,56 |
| glass_reduced_dark | pass | 0.0018 | 4.84 | 0.0163 % | 0.38 at 856,56 |
| glass_full_dark | pass | 0.0030 | 8.78 | 0.0491 % | 0.49 at 608,56 |
| glass_off_light | pass | 0.1190 | 1.06 | 0.0000 % | 0.70 at 592,248 |
| glass_reduced_light | pass | 0.0019 | 5.80 | 0.0222 % | 0.48 at 856,56 |
| glass_full_light | pass | 0.0043 | 10.38 | 0.0802 % | 0.72 at 608,56 |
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
| control_press_icon_0ms | pass | 0.0137 | 7.55 | 0.0333 % | 0.70 at 312,96 |
| control_press_icon_16ms | pass | 0.0137 | 7.55 | 0.0333 % | 0.70 at 312,96 |
| control_press_icon_50ms | pass | 0.0137 | 7.55 | 0.0292 % | 0.70 at 312,96 |
| control_press_icon_100ms | pass | 0.0137 | 8.58 | 0.0306 % | 0.70 at 312,96 |
| control_press_icon_150ms | pass | 0.0135 | 7.55 | 0.0258 % | 0.70 at 312,96 |
| control_press_icon_280ms | pass | 0.0136 | 7.55 | 0.0306 % | 0.70 at 312,96 |
| control_press_icon_450ms | pass | 0.0136 | 7.55 | 0.0306 % | 0.70 at 312,96 |
| control_press_button_0ms | pass | 0.0137 | 7.55 | 0.0333 % | 0.70 at 312,96 |
| control_press_button_16ms | pass | 0.0137 | 7.55 | 0.0333 % | 0.70 at 312,96 |
| control_press_button_50ms | pass | 0.0147 | 7.55 | 0.0394 % | 0.70 at 312,96 |
| control_press_button_100ms | pass | 0.0142 | 7.55 | 0.0323 % | 0.70 at 312,96 |
| control_press_button_150ms | pass | 0.0136 | 7.55 | 0.0326 % | 0.70 at 312,96 |
| control_press_button_280ms | pass | 0.0138 | 7.55 | 0.0312 % | 0.70 at 312,96 |
| control_press_button_450ms | pass | 0.0138 | 7.55 | 0.0312 % | 0.70 at 312,96 |
| control_press_prominent_0ms | pass | 0.0137 | 7.55 | 0.0333 % | 0.70 at 312,96 |
| control_press_prominent_16ms | pass | 0.0137 | 7.55 | 0.0333 % | 0.70 at 312,96 |
| control_press_prominent_50ms | pass | 0.0119 | 7.55 | 0.0333 % | 0.59 at 248,48 |
| control_press_prominent_100ms | pass | 0.0115 | 7.55 | 0.0333 % | 0.61 at 320,16 |
| control_press_prominent_150ms | pass | 0.0113 | 7.55 | 0.0333 % | 0.58 at 320,16 |
| control_press_prominent_280ms | pass | 0.0109 | 7.55 | 0.0333 % | 0.56 at 328,80 |
| control_press_prominent_450ms | pass | 0.0109 | 7.55 | 0.0333 % | 0.56 at 328,80 |
| control_press_chip_0ms | pass | 0.0137 | 7.55 | 0.0333 % | 0.70 at 312,96 |
| control_press_chip_16ms | pass | 0.0137 | 7.55 | 0.0333 % | 0.70 at 312,96 |
| control_press_chip_50ms | pass | 0.0141 | 7.62 | 0.0357 % | 0.70 at 312,96 |
| control_press_chip_100ms | pass | 0.0139 | 7.15 | 0.0329 % | 0.70 at 312,96 |
| control_press_chip_150ms | pass | 0.0138 | 6.55 | 0.0333 % | 0.70 at 312,96 |
| control_press_chip_280ms | pass | 0.0136 | 8.38 | 0.0316 % | 0.70 at 312,96 |
| control_press_chip_450ms | pass | 0.0136 | 8.38 | 0.0316 % | 0.70 at 312,96 |
| control_press_chosen_chip_0ms | pass | 0.0137 | 7.55 | 0.0333 % | 0.70 at 312,96 |
| control_press_chosen_chip_16ms | pass | 0.0137 | 7.55 | 0.0333 % | 0.70 at 312,96 |
| control_press_chosen_chip_50ms | pass | 0.0137 | 7.55 | 0.0333 % | 0.70 at 312,96 |
| control_press_chosen_chip_100ms | pass | 0.0137 | 7.55 | 0.0333 % | 0.70 at 312,96 |
| control_press_chosen_chip_150ms | pass | 0.0137 | 7.55 | 0.0333 % | 0.70 at 312,96 |
| control_press_chosen_chip_280ms | pass | 0.0137 | 7.55 | 0.0333 % | 0.70 at 312,96 |
| control_press_chosen_chip_450ms | pass | 0.0137 | 7.55 | 0.0333 % | 0.70 at 312,96 |
| control_hover_item_0ms | pass | 0.0137 | 7.55 | 0.0333 % | 0.70 at 312,96 |
| control_hover_item_16ms | pass | 0.0137 | 7.55 | 0.0333 % | 0.70 at 312,96 |
| control_hover_item_50ms | pass | 0.0137 | 7.55 | 0.0333 % | 0.70 at 312,96 |
| control_hover_item_100ms | pass | 0.0137 | 7.55 | 0.0333 % | 0.70 at 312,96 |
| control_hover_item_150ms | pass | 0.0137 | 7.55 | 0.0333 % | 0.70 at 312,96 |
| control_hover_item_280ms | pass | 0.0137 | 7.55 | 0.0333 % | 0.70 at 312,96 |
| control_hover_item_450ms | pass | 0.0137 | 7.55 | 0.0333 % | 0.70 at 312,96 |
| control_click_item_0ms | pass | 0.0137 | 7.55 | 0.0333 % | 0.70 at 312,96 |
| control_click_item_16ms | pass | 0.0137 | 7.55 | 0.0333 % | 0.70 at 312,96 |
| control_click_item_50ms | pass | 0.0137 | 7.55 | 0.0333 % | 0.70 at 312,96 |
| control_click_item_100ms | pass | 0.0137 | 7.55 | 0.0333 % | 0.70 at 312,96 |
| control_click_item_150ms | pass | 0.0137 | 7.55 | 0.0333 % | 0.70 at 312,96 |
| control_click_item_280ms | pass | 0.0137 | 7.55 | 0.0333 % | 0.70 at 312,96 |
| control_click_item_450ms | pass | 0.0137 | 7.55 | 0.0333 % | 0.70 at 312,96 |
| control_drag_slider_0ms | pass | 0.0137 | 7.55 | 0.0333 % | 0.70 at 312,96 |
| control_drag_slider_16ms | pass | 0.0137 | 7.55 | 0.0333 % | 0.70 at 312,96 |
| control_drag_slider_50ms | pass | 0.0137 | 7.55 | 0.0333 % | 0.70 at 312,96 |
| control_drag_slider_100ms | pass | 0.0137 | 7.55 | 0.0333 % | 0.70 at 312,96 |
| control_drag_slider_150ms | pass | 0.0137 | 7.55 | 0.0333 % | 0.70 at 312,96 |
| control_drag_slider_280ms | pass | 0.0137 | 7.55 | 0.0333 % | 0.70 at 312,96 |
| control_drag_slider_450ms | pass | 0.0137 | 7.55 | 0.0333 % | 0.70 at 312,96 |
| control_hover_row_0ms | pass | 0.0137 | 7.55 | 0.0333 % | 0.70 at 312,96 |
| control_hover_row_16ms | pass | 0.0137 | 7.55 | 0.0333 % | 0.70 at 312,96 |
| control_hover_row_50ms | pass | 0.0137 | 7.55 | 0.0333 % | 0.70 at 312,96 |
| control_hover_row_100ms | pass | 0.0137 | 7.55 | 0.0333 % | 0.70 at 312,96 |
| control_hover_row_150ms | pass | 0.0137 | 7.55 | 0.0333 % | 0.70 at 312,96 |
| control_hover_row_280ms | pass | 0.0137 | 7.55 | 0.0333 % | 0.70 at 312,96 |
| control_hover_row_450ms | pass | 0.0137 | 7.55 | 0.0333 % | 0.70 at 312,96 |
| control_press_row_0ms | pass | 0.0137 | 7.55 | 0.0333 % | 0.70 at 312,96 |
| control_press_row_16ms | pass | 0.0137 | 7.55 | 0.0333 % | 0.70 at 312,96 |
| control_press_row_50ms | pass | 0.0137 | 7.55 | 0.0333 % | 0.70 at 312,96 |
| control_press_row_100ms | pass | 0.0137 | 7.55 | 0.0333 % | 0.70 at 312,96 |
| control_press_row_150ms | pass | 0.0137 | 7.55 | 0.0333 % | 0.70 at 312,96 |
| control_press_row_280ms | pass | 0.0137 | 7.55 | 0.0333 % | 0.70 at 312,96 |
| control_press_row_450ms | pass | 0.0137 | 7.55 | 0.0333 % | 0.70 at 312,96 |
| control_press_card_0ms | pass | 0.0137 | 7.55 | 0.0333 % | 0.70 at 312,96 |
| control_press_card_16ms | pass | 0.0137 | 7.55 | 0.0333 % | 0.70 at 312,96 |
| control_press_card_50ms | pass | 0.0137 | 7.55 | 0.0333 % | 0.70 at 312,96 |
| control_press_card_100ms | pass | 0.0137 | 7.55 | 0.0333 % | 0.70 at 312,96 |
| control_press_card_150ms | pass | 0.0137 | 7.55 | 0.0333 % | 0.70 at 312,96 |
| control_press_card_280ms | pass | 0.0137 | 7.55 | 0.0333 % | 0.70 at 312,96 |
| control_press_card_450ms | pass | 0.0137 | 7.55 | 0.0333 % | 0.70 at 312,96 |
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
| window_panel_opens_16ms | pass | 0.0015 | 5.40 | 0.0173 % | 0.48 at 976,544 |
| window_panel_opens_50ms | pass | 0.0017 | 5.40 | 0.0200 % | 0.48 at 976,544 |
| window_panel_opens_100ms | pass | 0.0019 | 5.40 | 0.0219 % | 0.48 at 976,544 |
| window_panel_opens_150ms | pass | 0.0022 | 7.39 | 0.0266 % | 0.54 at 640,8 |
| window_panel_opens_280ms | pass | 0.0022 | 5.40 | 0.0262 % | 0.48 at 976,544 |
| window_panel_opens_450ms | pass | 0.0022 | 5.40 | 0.0259 % | 0.48 at 976,544 |
| window_panel_closes_16ms | pass | 0.0025 | 5.40 | 0.0288 % | 0.48 at 976,544 |
| window_panel_closes_50ms | pass | 0.0018 | 5.40 | 0.0208 % | 0.48 at 976,544 |
| window_panel_closes_100ms | pass | 0.0017 | 5.40 | 0.0200 % | 0.48 at 976,544 |
| window_panel_closes_150ms | pass | 0.0016 | 11.66 | 0.0175 % | 0.68 at 968,520 |
| window_panel_closes_280ms | pass | 0.0015 | 5.40 | 0.0173 % | 0.48 at 976,544 |
| window_panel_closes_450ms | pass | 0.0015 | 5.40 | 0.0181 % | 0.48 at 976,544 |
| window_page_16ms | pass | 0.0015 | 5.40 | 0.0181 % | 0.48 at 976,544 |
| window_page_50ms | pass | 0.0015 | 5.40 | 0.0162 % | 0.48 at 976,544 |
| window_page_100ms | pass | 0.0013 | 5.40 | 0.0136 % | 0.48 at 976,544 |
| window_page_150ms | pass | 0.0014 | 5.40 | 0.0141 % | 0.48 at 976,544 |
| window_page_280ms | pass | 0.0015 | 5.40 | 0.0166 % | 0.48 at 976,544 |
| window_page_450ms | pass | 0.0015 | 5.40 | 0.0170 % | 0.48 at 976,544 |
| page_equalizer | pass | 0.0037 | 7.62 | 0.0420 % | 0.42 at 280,312 |
| page_local_files | pass | 0.0056 | 5.13 | 0.0102 % | 0.73 at 48,0 |
| page_local_files_none | pass | 0.0019 | 6.34 | 0.0180 % | 0.40 at 208,48 |
| page_liked | pass | 0.0068 | 3.49 | 0.0045 % | 0.73 at 48,0 |
| page_saved_none | identical | 0 | 0 | 0 % | 0 |
| page_storage | pass | 0.0045 | 8.29 | 0.0559 % | 0.62 at 736,152 |
| page_storage_none | pass | 0.0039 | 8.49 | 0.0422 % | 0.58 at 736,152 |
| page_notices | pass | 0.0033 | 7.82 | 0.0456 % | 0.57 at 512,136 |
| page_import_idle | pass | 0.0032 | 6.45 | 0.0387 % | 0.44 at 736,136 |
| page_import_not_a_link | pass | 0.0020 | 6.45 | 0.0288 % | 0.44 at 736,136 |
| page_import_detected | pass | 0.0160 | 8.26 | 0.0507 % | 0.71 at 144,264 |
| page_import_duplicate | pass | 0.0155 | 6.46 | 0.0401 % | 0.71 at 224,216 |
| page_import_running | pass | 0.0009 | 21.20 | 0.0143 % | 1.26 at 360,136 |
| page_import_done | pass | 0.0087 | 7.51 | 0.0154 % | 0.61 at 8,184 |
| page_import_song | pass | 0.0125 | 7.49 | 0.0654 % | 0.61 at 8,184 |
| page_import_failed | pass | 0.0026 | 7.48 | 0.0385 % | 0.54 at 176,240 |
| page_unreleased | pass | 0.0007 | 5.92 | 0.0088 % | 0.39 at 16,24 |
| page_unreleased_albums | pass | 0.0154 | 5.92 | 0.0302 % | 2.21 at 488,152 |
| page_unreleased_open | pass | 0.0120 | 5.92 | 0.0235 % | 2.21 at 488,152 |
| page_unreleased_songs | pass | 0.0110 | 7.25 | 0.0405 % | 2.24 at 488,160 |
| page_settings | pass | 0.0051 | 7.97 | 0.0152 % | 1.24 at 680,1528 |
| page_welcome | pass | 0.0095 | 5.76 | 0.0226 % | 0.86 at 480,304 |
| page_welcome_theme | pass | 0.0080 | 9.29 | 0.0352 % | 0.97 at 520,296 |
| page_welcome_extras | pass | 0.0082 | 4.58 | 0.0117 % | 0.61 at 480,360 |
| page_sign_in_spotify | pass | 0.0016 | 7.07 | 0.0163 % | 0.50 at 16,240 |
| page_sign_in_refused | pass | 0.0106 | 6.48 | 0.0195 % | 0.73 at 96,344 |
| page_sync | pass | 0.0086 | 7.98 | 0.0494 % | 0.73 at 32,376 |
| page_sync_scrolled | pass | 0.0146 | 8.20 | 0.0724 % | 0.73 at 136,304 |
| page_sync_none | pass | 0.0042 | 7.97 | 0.0575 % | 0.59 at 456,224 |
| page_sync_name | pass | 0.0046 | 8.06 | 0.0572 % | 0.69 at 304,376 |
| page_pair | pass | 0.0021 | 7.05 | 0.0125 % | 0.55 at 16,592 |
| page_pair_failed | pass | 0.0021 | 5.92 | 0.0143 % | 0.39 at 16,24 |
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
| page_stats | pass | 0.0043 | 8.39 | 0.0158 % | 0.72 at 56,1792 |
| page_stats_none | pass | 0.0021 | 8.39 | 0.0237 % | 0.40 at 168,72 |
| page_wrapped_banner | pass | 0.0033 | 6.46 | 0.0428 % | 0.45 at 736,40 |
| m0_full_dark_scroll0 | pass | 0.0001 | 1.52 | 0.0000 % | 0.15 at 944,1024 |
| m0_full_dark_scroll130 | pass | 0.0001 | 2.10 | 0.0000 % | 0.17 at 944,1024 |
| m0_full_dark_scroll1777 | pass | 0.0002 | 2.55 | 0.0001 % | 0.18 at 936,1000 |
| m0_full_light_scroll130 | pass | 0.0002 | 3.91 | 0.0008 % | 0.30 at 944,1024 |
| m0_reduced_dark_scroll130 | pass | 0.0043 | 2.00 | 0.0000 % | 0.42 at 1808,1056 |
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
