// SPDX-License-Identifier: AGPL-3.0-or-later
//! The M0 scene, laid out as `ExpandedShell`, `PlayerBar` and a grid of `MediaCard` lay it out. Lengths in dp unless
//! a name says otherwise; the canvas is in pixels.

use std::collections::BTreeMap;

use blossom_ui::background::Background;
use blossom_ui::color::Rgba;
use blossom_ui::glass::{Glass, Quality, tint_alpha};
use blossom_ui::icons;
use blossom_ui::painter::{Icons, draw_artwork, draw_slider};
use blossom_ui::text::{BODY_MEDIUM, BODY_SMALL, Fonts, HEADLINE_MEDIUM, LABEL_LARGE, LABEL_MEDIUM, Label, TITLE_SMALL, Type};
use blossom_ui::theme::{Colors, DARK, DEFAULT_PALETTE, LIGHT, RADIUS_FULL, RADIUS_LARGE, RADIUS_SMALL};
use skia_safe::{Canvas, Image, Paint, RRect, Rect};

const EDGE: f32 = 12.0;
const SIDEBAR: f32 = 260.0;
const BAR: f32 = 88.0;
pub const CARD: f32 = 152.0;
const GAP: f32 = 16.0;
const CARD_RADIUS: f32 = 14.0;
const POSITION: f32 = 61_000.0 / 184_000.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub quality: Quality,
    pub dark: bool,
    pub scale: f32,
}

struct Card {
    title: Label,
    subtitle: Label,
}

struct NavItem {
    icon: &'static [&'static str],
    label: Label,
    selected: bool,
}

pub struct Scene {
    look: Look,
    /// Window size in pixels.
    size: (f32, f32),
    count: usize,
    scroll: f32,
    colors: Colors,
    fonts: Fonts,
    icons: Icons,
    background: Background,
    sidebar: Glass,
    bar: Glass,
    play: Glass,
    title: Label,
    nav: Vec<NavItem>,
    playlists: Label,
    no_playlists: Label,
    track: Label,
    artist: Label,
    /// Cover, 8 dp, one line of title and one of subtitle, in dp.
    card_height: f32,
    /// Text of the cards on screen, and only those.
    cards: BTreeMap<usize, Card>,
}

impl Scene {
    /// `size` in pixels.
    pub fn new(size: (f32, f32), look: Look, count: usize) -> Self {
        let Look { dark, scale, .. } = look;
        let colors = if dark { DARK } else { LIGHT };
        let fonts = Fonts::new();
        let (sidebar, bar, play) = panels(size, look, &colors);
        let text = |s: &str, kind: Type, color: Rgba, width: f32| fonts.lay_out(s, kind, color, scale, width * scale, 1);
        let inner = SIDEBAR - 2.0 * EDGE;
        let nav = [
            ("Home", icons::HOME, true),
            ("Search", icons::SEARCH, false),
            ("Library", icons::LIBRARY_MUSIC_OUTLINED, false),
            ("Stats", icons::QUERY_STATS_OUTLINED, false),
            ("Settings", icons::SETTINGS_OUTLINED, false),
        ]
        .into_iter()
        .map(|(name, icon, selected)| {
            let color = if selected { colors.accent } else { colors.on_surface };
            NavItem { icon, label: text(name, LABEL_LARGE, color, inner - 56.0), selected }
        })
        .collect();
        // A single line is as tall as the font, not as the style's line height: Compose trims the first and last line.
        let card_height = CARD + 8.0 + (text("0", TITLE_SMALL, colors.on_surface, CARD).height + text("0", BODY_SMALL, colors.on_surface, CARD).height) / scale;
        let mut scene = Self {
            look,
            size,
            count,
            scroll: 0.0,
            colors,
            title: text("blossom", HEADLINE_MEDIUM, colors.on_surface, inner - 12.0),
            nav,
            playlists: text("Playlists", LABEL_MEDIUM, colors.on_surface_variant, inner - 12.0),
            no_playlists: text("No playlists yet", BODY_MEDIUM, colors.on_surface_variant, inner - 24.0),
            track: text("Pink + White", TITLE_SMALL, colors.on_surface, 300.0),
            artist: text("Frank Ocean", BODY_SMALL, colors.on_surface_variant, 300.0),
            fonts,
            icons: Icons::default(),
            background: Background::new(),
            sidebar,
            bar,
            play,
            card_height,
            cards: BTreeMap::new(),
        };
        scene.lay_out_visible();
        scene
    }

    pub fn resize(&mut self, size: (f32, f32)) {
        self.size = size;
        (self.sidebar, self.bar, self.play) = panels(size, self.look, &self.colors);
        self.scroll_to(self.scroll);
    }

    /// Where the grid ends, in dp.
    pub fn max_scroll(&self) -> f32 {
        let rows = self.count.div_ceil(self.columns()) as f32;
        let content = rows * self.card_height + (rows - 1.0).max(0.0) * GAP + BAR + EDGE;
        (content - self.page().height()).max(0.0)
    }

    pub fn scroll(&self) -> f32 {
        self.scroll
    }

    pub fn scroll_to(&mut self, dp: f32) {
        self.scroll = dp.clamp(0.0, self.max_scroll());
        self.lay_out_visible();
    }

    /// The page in dp.
    fn page(&self) -> Rect {
        let (w, h) = (self.size.0 / self.look.scale, self.size.1 / self.look.scale);
        Rect::new(EDGE + SIDEBAR + EDGE, EDGE, w - EDGE, h - EDGE)
    }

    fn columns(&self) -> usize {
        (((self.page().width() + GAP) / (CARD + GAP)) as usize).max(1)
    }

    /// The cards that touch the page, bottom padding included.
    pub fn visible(&self) -> std::ops::Range<usize> {
        let row = self.card_height + GAP;
        let first = ((self.scroll + GAP) / row) as usize;
        let last = ((self.scroll + self.page().height()) / row).ceil() as usize;
        let columns = self.columns();
        (first * columns).min(self.count)..(last * columns).min(self.count)
    }

    fn lay_out_visible(&mut self) {
        let visible = self.visible();
        self.cards.retain(|i, _| visible.contains(i));
        let scale = self.look.scale;
        for i in visible {
            let (fonts, colors) = (&self.fonts, &self.colors);
            self.cards.entry(i).or_insert_with(|| Card {
                title: fonts.lay_out(&format!("Cover {:03}", i + 1), TITLE_SMALL, colors.on_surface, scale, CARD * scale, 2),
                subtitle: fonts.lay_out(&format!("Artist {:02}", i % 40 + 1), BODY_SMALL, colors.on_surface_variant, scale, CARD * scale, 1),
            });
        }
    }

    /// Draws one frame. `cover` finds a loaded cover, `thumb` is the playing track's at the bar's size.
    pub fn draw(&self, canvas: &Canvas, phase: f32, cover: &dyn Fn(usize) -> Option<Image>, thumb: Option<&Image>) {
        let background = |c: &Canvas| self.background.draw(c, self.size, &DEFAULT_PALETTE, self.look.dark, phase);
        let behind = |c: &Canvas| {
            background(c);
            self.draw_page(c, cover);
        };
        // The page comes after the sidebar, so the sidebar's shadow falls behind it.
        background(canvas);
        self.sidebar.draw(canvas, &behind, &|c| self.draw_sidebar(c));
        self.draw_page(canvas, cover);
        self.bar.draw(canvas, &behind, &|c| self.draw_bar(c, &background, thumb));
    }

    fn px(&self, dp: f32) -> f32 {
        dp * self.look.scale
    }

    fn draw_page(&self, canvas: &Canvas, cover: &dyn Fn(usize) -> Option<Image>) {
        let page = self.page();
        canvas.save();
        canvas.clip_rect(Rect::new(0.0, self.px(page.top), self.size.0, self.px(page.bottom)), None, true);
        let columns = self.columns();
        for (i, card) in &self.cards {
            let x = self.px(page.left + (i % columns) as f32 * (CARD + GAP));
            let y = self.px(page.top + (i / columns) as f32 * (self.card_height + GAP) - self.scroll);
            let art = Rect::from_xywh(x, y, self.px(CARD), self.px(CARD));
            draw_artwork(canvas, &self.icons, cover(*i).as_ref(), art, self.px(CARD_RADIUS), self.px(28.0), &DEFAULT_PALETTE);
            card.title.draw(canvas, x, y + self.px(CARD + 8.0));
            card.subtitle.draw(canvas, x, y + self.px(CARD + 8.0) + card.title.height);
        }
        canvas.restore();
    }

    /// Inside the sidebar: the app's name, navigation, playlists.
    fn draw_sidebar(&self, canvas: &Canvas) {
        let mut y = EDGE + 8.0;
        self.title.draw(canvas, self.px(EDGE + 12.0), self.px(y));
        let height = |label: &Label| label.height / self.look.scale;
        y += height(&self.title) + 12.0 + 2.0;
        for item in &self.nav {
            const ROW: f32 = 40.0;
            if item.selected {
                let row = Rect::from_xywh(self.px(EDGE), self.px(y), self.px(SIDEBAR - 2.0 * EDGE), self.px(ROW));
                let mut paint = Paint::default();
                let fill = if self.look.dark { Rgba::WHITE.with_alpha(0.16) } else { Rgba::BLACK.with_alpha(0.08) };
                paint.set_anti_alias(true).set_color(fill.skia());
                canvas.save();
                canvas.clip_rrect(RRect::new_rect_xy(row, self.px(RADIUS_SMALL), self.px(RADIUS_SMALL)), None, true);
                canvas.draw_rect(row, &paint);
                canvas.restore();
            }
            let tint = if item.selected { self.colors.accent } else { self.colors.on_surface };
            self.icons.draw(canvas, item.icon, self.px(EDGE + 12.0), self.px(y + 10.0), self.px(20.0), tint);
            item.label.draw(canvas, self.px(EDGE + 44.0), self.px(y) + ((self.px(ROW) - item.label.height) / 2.0).round());
            y += ROW;
        }
        y += 2.0 + 20.0;
        self.playlists.draw(canvas, self.px(EDGE + 12.0), self.px(y));
        y += height(&self.playlists) + 6.0 + 2.0;
        self.no_playlists.draw(canvas, self.px(EDGE + 12.0), self.px(y));
    }

    /// Inside the player bar. The play button is glass over the background alone, as in the app.
    fn draw_bar(&self, canvas: &Canvas, background: &dyn Fn(&Canvas), thumb: Option<&Image>) {
        let colors = &self.colors;
        let origin = self.bar.rect();
        let icon = |glyph: &'static [&'static str], x: f32, y: f32, size: f32, tint: Rgba| {
            self.icons.draw(canvas, glyph, self.px(x).round(), self.px(y).round(), self.px(size), tint);
        };
        /// An icon centred in a round button of `button` dp whose left edge is `x`.
        fn inset(button: f32, icon: f32) -> f32 {
            (button - icon) / 2.0
        }

        let art = Rect::from_xywh(self.px(16.0), self.px(16.0), self.px(56.0), self.px(56.0));
        draw_artwork(canvas, &self.icons, thumb, art, self.px(12.0), self.px(28.0), &DEFAULT_PALETTE);
        let text_x = self.px(16.0 + 56.0 + 12.0);
        let text_y = ((self.px(BAR) - self.track.height - self.artist.height) / 2.0).round();
        self.track.draw(canvas, text_x, text_y);
        self.artist.draw(canvas, text_x, text_y + self.track.height);
        let like = (text_x + self.track.width.max(self.artist.width)) / self.look.scale + 12.0;
        icon(icons::FAVORITE_BORDER, like + inset(40.0, 20.0), 24.0 + inset(40.0, 20.0), 20.0, colors.on_surface_variant);

        let (left, middle, right) = bar_columns(origin.width() / self.look.scale);
        let transport = 16.0 + left + (middle - TRANSPORT) / 2.0;
        let mut x = transport;
        for (glyph, button, tint) in [
            (icons::SHUFFLE, 44.0, colors.accent),
            (icons::SKIP_PREVIOUS, 40.0, colors.on_surface),
            (icons::PAUSE, 44.0, colors.on_surface),
            (icons::SKIP_NEXT, 40.0, colors.on_surface),
            (icons::REPEAT, 44.0, colors.accent),
        ] {
            let y = 8.0 + (44.0 - button) / 2.0;
            if glyph.as_ptr() == icons::PAUSE.as_ptr() {
                let behind = |c: &Canvas| {
                    c.translate((-origin.left, -origin.top));
                    background(c);
                };
                self.play.draw(canvas, &behind, &|c| {
                    let at = self.px(inset(44.0, 22.0));
                    self.icons.draw(c, icons::PAUSE, at, at, self.px(22.0), tint);
                });
            } else {
                icon(glyph, x + inset(button, 22.0), y + inset(button, 22.0), 22.0, tint);
            }
            x += button + 10.0;
        }
        let seek = Rect::from_xywh(self.px(16.0 + left), self.px(52.0), self.px(middle), self.px(28.0));
        draw_slider(canvas, seek, POSITION, self.look.scale, colors);

        let end = 16.0 + left + middle + right;
        icon(icons::QUEUE_MUSIC, end - 40.0 + 10.0, 34.0, 20.0, colors.on_surface);
        icon(icons::LYRICS, end - 80.0 + 10.0, 34.0, 20.0, colors.on_surface);
        let volume = Rect::from_xywh(self.px(end - 80.0 - 102.0), self.px(30.0), self.px(94.0), self.px(28.0));
        draw_slider(canvas, volume, 1.0, self.look.scale, colors);
        icon(icons::VOLUME_UP, end - 80.0 - 110.0 - 20.0, 34.0, 20.0, colors.on_surface_variant);
    }
}

/// Shuffle, previous, play, next, repeat and the four gaps.
const TRANSPORT: f32 = 44.0 + 40.0 + 44.0 + 40.0 + 44.0 + 4.0 * 10.0;

/// The bar's three columns, weighted 1 : 1.4 : 1 of what its padding leaves.
fn bar_columns(width: f32) -> (f32, f32, f32) {
    let unit = (width - 32.0) / 3.4;
    let (left, middle) = (unit.round(), (unit * 1.4).round());
    (left, middle, width - 32.0 - left - middle)
}

fn panels(size: (f32, f32), look: Look, colors: &Colors) -> (Glass, Glass, Glass) {
    let Look { quality, dark, scale } = look;
    let tint = colors.surface.with_alpha(tint_alpha(quality, dark, colors.surface, colors.on_surface, DEFAULT_PALETTE.dominant));
    let (w, h) = (size.0 / scale, size.1 / scale);
    let glass = |x: f32, y: f32, w: f32, h: f32, radius: f32| {
        let rect = Rect::from_xywh((x * scale).round(), (y * scale).round(), (w * scale).round(), (h * scale).round());
        Glass::new(rect, radius * scale, scale, quality, tint)
    };
    let sidebar = glass(EDGE, EDGE, SIDEBAR, h - 3.0 * EDGE - BAR, RADIUS_LARGE);
    let bar = glass(EDGE, h - EDGE - BAR, w - 2.0 * EDGE, BAR, RADIUS_LARGE);
    let (left, middle, _) = bar_columns(w - 2.0 * EDGE);
    let play = glass(16.0 + left + (middle - TRANSPORT) / 2.0 + 44.0 + 10.0 + 40.0 + 10.0, 8.0, 44.0, 44.0, RADIUS_FULL);
    (sidebar, bar, play)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visible_cards_follow_the_scroll() {
        let look = Look { quality: Quality::Off, dark: true, scale: 1.0 };
        let mut scene = Scene::new((1920.0, 1080.0), look, 200);
        assert_eq!(scene.columns(), 9);
        assert_eq!(scene.visible(), 0..54);
        scene.scroll_to(1_777.0);
        assert_eq!(scene.visible(), 72..126);
        assert_eq!(scene.cards.len(), 54);
        scene.scroll_to(1e9);
        assert_eq!(scene.visible().end, 200);
    }

    #[test]
    fn bar_columns_at_full_hd() {
        assert_eq!(bar_columns(1896.0), (548.0, 768.0, 548.0));
    }
}
