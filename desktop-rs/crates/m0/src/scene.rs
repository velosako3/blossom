// SPDX-License-Identifier: AGPL-3.0-or-later
//! The M0 scene: the real shell and player bar around a grid of `MediaCard`s, with one song that is always playing.

use std::rc::Rc;

use blossom_shell::model::{Destination, Message, Page, Playback, Repeat, Track};
use blossom_shell::shell::{BAR_SPACE, Sidebar, shell};
use blossom_ui::background::Background;
use blossom_ui::components::media_card;
use blossom_ui::glass::Quality;
use blossom_ui::theme::{Colors, DARK, DEFAULT_PALETTE, LIGHT};
use blossom_ui::tree::{Theme, Tree};
use blossom_ui::view::{Kind, Lazy, View, row};
use skia_safe::{Canvas, Image};

pub const CARD: f32 = 152.0;
const GAP: f32 = 16.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub quality: Quality,
    pub dark: bool,
    pub scale: f32,
}

pub struct Scene {
    pub tree: Tree<Message>,
    background: Background,
    count: usize,
}

/// The address the scene gives a cover.
pub fn cover(index: usize) -> Rc<str> {
    index.to_string().into()
}

impl Scene {
    /// `size` in pixels.
    pub fn new(size: (f32, f32), look: Look, count: usize) -> Self {
        let colors = if look.dark { DARK } else { LIGHT };
        let theme = Theme { colors, palette: DEFAULT_PALETTE, quality: look.quality, reduce_motion: true, scale: look.scale };
        let mut scene = Self { tree: Tree::new(theme, size), background: Background::new(), count };
        scene.show();
        scene
    }

    fn show(&mut self) {
        let track = Track { id: "ytm:m0".into(), title: "Pink + White".into(), artists: "Frank Ocean".into(), cover: Some(cover(0)), duration_ms: 184_000 };
        let playback = Playback { track: Some(track), playing: true, shuffle: true, repeat: Repeat::All, position_ms: 61_000, duration_ms: 184_000, liked: Some(false), ..Default::default() };
        let colors = self.tree.theme().colors;
        self.tree.show(shell(&Sidebar { page: Page::Home, playlists: None, version: 0, current: &Destination::Top(Page::Home) }, grid(self.count, colors), None, &playback, &colors));
    }

    pub fn resize(&mut self, size: (f32, f32)) {
        self.tree.resize(size);
        self.show();
    }

    /// Draws one frame. `image` finds a loaded cover by its address and size.
    pub fn draw(&self, canvas: &Canvas, phase: f32, image: &dyn Fn(&Rc<str>, i32) -> Option<Image>) {
        let theme = self.tree.theme();
        self.tree.draw(canvas, &|c| self.background.draw(c, self.tree.size(), &theme.palette, theme.colors.is_dark, phase), image);
    }
}

/// `LazyVerticalGrid(GridCells.FixedSize(152.dp))` of `count` cards.
fn grid(count: usize, colors: Colors) -> View<Message> {
    let columns = |width: f32| (((width + GAP) / (CARD + GAP)) as usize).max(1);
    let card = move |i: usize| {
        let (title, artist) = (format!("Cover {:03}", i + 1), format!("Artist {:02}", i % 40 + 1));
        media_card(title.into(), Some(artist.into()), Some(cover(i)), false, CARD, &colors, Message::SkipTo(i))
    };
    View::new(Kind::Lazy(Lazy {
        version: 0,
        gap: GAP,
        end: BAR_SPACE,
        bar: None,
        count: Rc::new(move |width| count.div_ceil(columns(width))),
        row: Rc::new(move |width, i| {
            let columns = columns(width);
            row((i * columns..count.min((i + 1) * columns)).map(card).collect()).gap(GAP).fill_width()
        }),
    }))
}
