// SPDX-License-Identifier: AGPL-3.0-or-later
//! What `GlassComponentsUiTest` checks, and what the pictures can't show. How things look is compared with Compose by
//! `m0-compare`.

use std::rc::Rc;

use super::*;
use crate::components::{button, slider};
use crate::theme::{DARK, DEFAULT_PALETTE};
use crate::view::{Lazy, column, row};

#[derive(Clone, Debug, PartialEq)]
enum Sent {
    Click(usize),
    Value(f32),
    Done,
}

fn tree(size: (f32, f32), view: View<Sent>) -> Tree<Sent> {
    let theme = Theme { colors: DARK, palette: DEFAULT_PALETTE, quality: Quality::Off, reduce_motion: true, scale: 1.0 };
    let mut tree = Tree::new(theme, size);
    tree.show(row(vec![view]).fill());
    tree
}

fn press_me() -> View<Sent> {
    button("Tap me", None, false, true, &DARK, Sent::Click(1))
}

#[test]
fn a_click_counts_once_and_only_where_it_started() {
    let mut tree = tree((300.0, 100.0), press_me());
    tree.pointer_moved(20.0, 20.0);
    tree.pointer_down();
    assert!(tree.take_messages().is_empty());
    tree.pointer_up();
    assert_eq!(tree.take_messages(), [Sent::Click(1)]);
    // Leaving lets go, and coming back doesn't take hold again.
    tree.pointer_down();
    tree.pointer_moved(290.0, 90.0);
    tree.pointer_moved(20.0, 20.0);
    tree.pointer_up();
    assert!(tree.take_messages().is_empty());
}

#[test]
fn a_disabled_button_does_nothing() {
    let mut tree = tree((300.0, 100.0), press_me().enabled(false));
    tree.pointer_moved(20.0, 20.0);
    tree.pointer_down();
    tree.pointer_up();
    assert!(!tree.key_down(Key::Tab));
    assert!(tree.take_messages().is_empty());
}

#[test]
fn the_keyboard_presses_buttons() {
    let mut tree = tree((300.0, 100.0), row(vec![press_me(), button("Other", None, false, true, &DARK, Sent::Click(2))]));
    assert!(!tree.key_down(Key::Space), "nothing has the keyboard yet, so the app gets the key");
    tree.key_down(Key::Tab);
    tree.key_down(Key::Tab);
    assert!(tree.key_down(Key::Enter));
    // Held keys repeat, but click once.
    assert!(tree.key_down(Key::Enter));
    assert!(tree.key_up(Key::Enter));
    assert_eq!(tree.take_messages(), [Sent::Click(2)]);
}

#[test]
fn a_slider_follows_a_drag_a_click_and_the_arrows() {
    let mut tree = tree((300.0, 100.0), slider("Seek", 0.5, Sent::Value, Some(Sent::Done)));
    tree.pointer_moved(0.0, 16.0);
    tree.pointer_down();
    tree.pointer_moved(150.0, 16.0);
    tree.pointer_moved(400.0, 16.0);
    assert_eq!(tree.take_messages(), [Sent::Value(0.5), Sent::Value(1.0)]);
    tree.pointer_up();
    assert_eq!(tree.take_messages(), [Sent::Done]);
    tree.pointer_moved(75.0, 16.0);
    tree.pointer_down();
    tree.pointer_up();
    assert_eq!(tree.take_messages(), [Sent::Value(0.25), Sent::Done]);
    tree.key_down(Key::Tab);
    assert!(tree.key_down(Key::Right));
    assert_eq!(tree.take_messages(), [Sent::Value(0.55), Sent::Done]);
}

fn list(rows: usize) -> View<Sent> {
    let item = |_, i| row(vec![]).height(40.0).fill_width().on_click(Sent::Click(i));
    View::new(Kind::Lazy(Lazy { version: 0, gap: 10.0, end: 100.0, count: Rc::new(move |_| rows), row: Rc::new(item) })).fill()
}

fn click_at(tree: &mut Tree<Sent>, y: f32) -> Vec<Sent> {
    tree.pointer_moved(50.0, y);
    tree.pointer_down();
    tree.pointer_up();
    tree.take_messages()
}

#[test]
fn a_list_lays_out_what_is_in_view_and_stops_at_its_ends() {
    let mut tree = tree((200.0, 400.0), list(1_000));
    assert_eq!(click_at(&mut tree, 5.0), [Sent::Click(0)]);
    assert!(tree.states.values().filter_map(|s| s.list.as_ref()).all(|list| list.rows.len() == 8));
    tree.wheel(Wheel::Pixels(-501.0));
    assert_eq!(click_at(&mut tree, 5.0), [Sent::Click(10)]);
    tree.wheel(Wheel::Pixels(-1e6));
    // 100 dp stay free below the last row.
    assert_eq!(click_at(&mut tree, 299.0), [Sent::Click(999)]);
    assert!(click_at(&mut tree, 301.0).is_empty());
    tree.wheel(Wheel::Pixels(1e6));
    assert_eq!(click_at(&mut tree, 5.0), [Sent::Click(0)]);
    assert!(tree.states.len() < 5, "states of rows that are gone are kept: {}", tree.states.len());
}

#[test]
fn a_short_list_does_not_scroll() {
    let mut tree = tree((200.0, 400.0), list(3));
    tree.pointer_moved(50.0, 5.0);
    tree.wheel(Wheel::Pixels(-50.0));
    assert_eq!(click_at(&mut tree, 5.0), [Sent::Click(0)]);
}

#[test]
fn the_wheel_scrolls_in_steps_and_comes_to_rest() {
    let mut tree = tree((200.0, 400.0), list(1_000));
    tree.pointer_moved(50.0, 5.0);
    tree.wheel(Wheel::Notches(-1.0));
    // 3 lines of a twentieth of the height on Windows, of its square root elsewhere: the same at 400.
    let notch = 60;
    let position = |tree: &Tree<Sent>| tree.states.values().find_map(|s| s.list.as_ref()).map(|l| l.first as i32 * 50 + l.offset);
    assert_eq!(position(&tree), Some(6), "6 dp at once");
    let mut frames = 0;
    while tree.frame(frames * 16 * crate::motion::NANOS_PER_MS) {
        frames += 1;
    }
    assert_eq!(position(&tree), Some(notch));
    assert_eq!(frames, 4, "54 dp at 1 dp a millisecond");
}

#[test]
fn an_element_keeps_its_state_when_the_view_is_rebuilt() {
    let view = |label: &'static str| row(vec![column(vec![button(label, None, false, true, &DARK, Sent::Click(1))])]);
    let mut tree = tree((300.0, 100.0), view("One"));
    tree.pointer_moved(20.0, 20.0);
    tree.pointer_down();
    tree.show(row(vec![view("Two")]).fill());
    tree.pointer_up();
    assert_eq!(tree.take_messages(), [Sent::Click(1)]);
}
