// SPDX-License-Identifier: AGPL-3.0-or-later
//! What `GlassComponentsUiTest` checks, and what the pictures can't show. How things look is compared with Compose by
//! `m0-compare`.

use std::rc::Rc;

use super::*;
use crate::components::{self, button, slider};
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
    View::new(Kind::Lazy(Lazy { version: 0, gap: 10.0, end: 100.0, bar: None, count: Rc::new(move |_| rows), row: Rc::new(item) })).fill()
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

fn field(value: &str) -> View<String> {
    crate::components::text_field(value.into(), "Search".into(), crate::icons::SEARCH, None, &DARK, |text| text, Some("Enter".into()))
}

fn field_tree(value: &str) -> Tree<String> {
    let theme = Theme { colors: DARK, palette: DEFAULT_PALETTE, quality: Quality::Off, reduce_motion: true, scale: 1.0 };
    let mut tree = Tree::new(theme, (300.0, 60.0));
    tree.show(row(vec![field(value)]).fill());
    tree
}

#[test]
fn typing_edits_the_text_and_tells_the_app_what_it_is_now() {
    let mut tree = field_tree("");
    assert!(!tree.typing());
    tree.pointer_moved(5.0, 24.0);
    assert!(tree.over_text(), "the edge of the field belongs to the text");
    tree.pointer_down();
    tree.pointer_up();
    assert!(tree.typing());
    // The keys come faster than the app can show the text again.
    for text in ["h", "é", "👩‍👩‍👧 ok\n"] {
        tree.type_text(text);
    }
    assert_eq!(tree.take_messages(), ["h", "hé", "hé👩‍👩‍👧 ok"]);
    tree.show(row(vec![field("hé👩‍👩‍👧 ok")]).fill());
    assert!(tree.typing(), "showing the same text again leaves the cursor alone");
    tree.edit(Edit::WordLeft, false);
    tree.edit(Edit::Left, false);
    tree.edit(Edit::Backspace, false);
    assert_eq!(tree.take_messages(), ["hé ok"], "a family is one character");
    tree.edit(Edit::Start, true);
    assert_eq!(tree.selected_text(), Some("hé"));
    tree.type_text("I'm");
    assert_eq!(tree.take_messages(), ["I'm ok"]);
    tree.edit(Edit::Undo, false);
    tree.edit(Edit::Redo, false);
    tree.edit(Edit::SelectAll, false);
    tree.edit(Edit::Delete, false);
    assert_eq!(tree.take_messages(), ["hé ok", "I'm ok", ""]);
    tree.edit(Edit::Backspace, false);
    assert!(tree.take_messages().is_empty(), "nothing changed");
    tree.key_down(Key::Enter);
    assert_eq!(tree.take_messages(), ["Enter"]);
    assert!(!tree.key_down(Key::Left), "arrows are for the text, not for a control");
}

#[test]
fn the_pointer_places_the_cursor_and_selects() {
    let mut tree = field_tree("one two three");
    let place = |tree: &mut Tree<String>, x: f32, clicks| {
        tree.pointer_moved(x, 24.0);
        tree.pointer_down_again(clicks);
    };
    place(&mut tree, 290.0, 1);
    tree.pointer_moved(0.0, 24.0);
    assert_eq!(tree.selected_text(), Some("one two three"));
    tree.pointer_up();
    // The text starts at 46: 16 of padding, a 20 wide icon and a gap of 10.
    place(&mut tree, 50.0, 1);
    tree.pointer_up();
    place(&mut tree, 50.0, 2);
    tree.pointer_up();
    assert_eq!(tree.selected_text(), Some("one"));
    place(&mut tree, 50.0, 3);
    assert_eq!(tree.selected_text(), Some("one two three"));
}

#[test]
fn an_input_method_composes_before_it_types() {
    let mut tree = field_tree("ab");
    tree.focus_input();
    tree.edit(Edit::Left, false);
    tree.compose("にh");
    assert!(tree.take_messages().is_empty());
    let composing = tree.cursor_area().unwrap().left;
    tree.compose("");
    assert!(tree.cursor_area().unwrap().left < composing);
    tree.type_text("日");
    assert_eq!(tree.take_messages(), ["a日b"]);
}

/// Twenty cards of 100 with gaps of 10 in 300 pixels, in the second row of a list.
fn strips() -> Tree<Sent> {
    let card = |i| row(vec![]).size(100.0, 40.0).on_click(Sent::Click(i));
    let list = View::new(Kind::Lazy(Lazy {
        version: 0,
        gap: 0.0,
        end: 0.0,
        bar: Some(20.0),
        count: Rc::new(|_| 50),
        row: Rc::new(move |_, i| if i == 1 { crate::view::strip((0..20).map(card).collect()).gap(10.0).edges(15.0, 0.0, 15.0, 20.0) } else { row(vec![]).fill_width().height(60.0) }),
    }));
    tree((300.0, 200.0), list.fill())
}

fn click(tree: &mut Tree<Sent>, x: f32, y: f32) -> Vec<Sent> {
    tree.pointer_moved(x, y);
    tree.pointer_down();
    tree.pointer_up();
    tree.take_messages()
}

#[test]
fn a_row_scrolls_sideways_and_remembers_where_it_was() {
    let mut tree = strips();
    assert_eq!(click(&mut tree, 20.0, 80.0), [Sent::Click(0)]);
    tree.wheel_sideways(Wheel::Pixels(-220.0));
    assert_eq!(click(&mut tree, 20.0, 80.0), [Sent::Click(2)]);
    tree.wheel_sideways(Wheel::Pixels(-10_000.0));
    assert_eq!(click(&mut tree, 270.0, 80.0), [Sent::Click(19)], "it ends with the last card and the padding");
    // The upright wheel is for the list around it.
    tree.wheel(Wheel::Pixels(-500.0));
    tree.show(row(vec![]).fill());
    let mut tree = strips();
    tree.wheel_sideways(Wheel::Pixels(-220.0));
    assert!(click(&mut tree, 20.0, 20.0).is_empty());
    tree.pointer_moved(20.0, 80.0);
    tree.wheel_sideways(Wheel::Pixels(-220.0));
    tree.wheel(Wheel::Pixels(-500.0));
    assert!(click(&mut tree, 20.0, 80.0).is_empty());
    tree.wheel(Wheel::Pixels(500.0));
    assert_eq!(click(&mut tree, 20.0, 80.0), [Sent::Click(2)]);
}

#[test]
fn scrollbars_can_be_dragged_and_clicked() {
    let mut tree = strips();
    // The thumb of the list is 32 long at the least, on a bar of 180.
    tree.pointer_moved(295.0, 5.0);
    tree.pointer_down();
    tree.pointer_moved(295.0, 1_000.0);
    assert!(!tree.scroll_by(0.0), "at the end");
    tree.pointer_moved(295.0, 5.0);
    tree.pointer_up();
    assert!(tree.take_messages().is_empty());
    // The one of the row lies in the padding under the cards.
    tree.pointer_moved(200.0, 115.0);
    tree.pointer_down();
    tree.pointer_moved(1_000.0, 115.0);
    tree.pointer_up();
    assert!(tree.take_messages().is_empty());
    assert_eq!(click(&mut tree, 270.0, 80.0), [Sent::Click(19)]);
}

#[test]
fn an_overlay_is_placed_in_its_parent() {
    let over = row(vec![]).height(20.0).on_click(Sent::Click(1)).overlay(crate::view::Overlay { left: Some(0.0), right: Some(0.0), bottom: Some(10.0), top: None });
    let mut tree = tree((100.0, 200.0), crate::view::column(vec![row(vec![]).height(40.0), row(vec![over]).fill()]).fill());
    assert!(click(&mut tree, 50.0, 195.0).is_empty());
    assert_eq!(click(&mut tree, 50.0, 175.0), [Sent::Click(1)]);
}

#[test]
fn a_key_is_not_a_place() {
    let button = |i| row(vec![]).size(50.0, 20.0).on_click(Sent::Click(i));
    let mut tree = tree((100.0, 100.0), crate::view::column(vec![row(vec![button(1)]), row(vec![button(2)]).key(0)]));
    assert_eq!(click(&mut tree, 10.0, 10.0), [Sent::Click(1)]);
    assert_eq!(click(&mut tree, 10.0, 30.0), [Sent::Click(2)]);
}

/// Rows 40 dp high with a handle at the right; the message says where each one went.
fn movable(order: &[usize], version: u64) -> View<Sent> {
    let order: Rc<[usize]> = order.into();
    let count = order.len();
    let item = move |_, i: usize| {
        let handle = row(vec![]).size(40.0, 40.0).handle(0..count, |from, to| Sent::Click(from * 10 + to), Sent::Done);
        let key = order[i] as u64;
        row(vec![row(vec![]).height(40.0).weight(1.0).on_click(Sent::Click(order[i])), handle]).fill_width().on_swipe(Sent::Click(100 + i)).key(key)
    };
    View::new(Kind::Lazy(Lazy { version, gap: 0.0, end: 0.0, bar: None, count: Rc::new(move |_| count), row: Rc::new(item) })).fill()
}

#[test]
fn a_row_is_carried_to_another_place() {
    let mut tree = tree((200.0, 400.0), movable(&[0, 1, 2, 3], 0));
    tree.pointer_moved(180.0, 10.0);
    tree.pointer_down();
    tree.pointer_moved(180.0, 45.0);
    assert!(tree.take_messages().is_empty(), "not past the middle of the next row");
    tree.pointer_moved(180.0, 95.0);
    assert_eq!(tree.take_messages(), [Sent::Click(2)], "from 0 to 2");
    tree.pointer_moved(180.0, 96.0);
    assert!(tree.take_messages().is_empty(), "the app hasn't shown the new order yet");
    tree.show(row(vec![movable(&[1, 2, 0, 3], 1)]).fill());
    tree.pointer_moved(180.0, 45.0);
    assert_eq!(tree.take_messages(), [Sent::Click(21)], "back up by one");
    tree.show(row(vec![movable(&[1, 0, 2, 3], 2)]).fill());
    tree.pointer_up();
    assert_eq!(tree.take_messages(), [Sent::Done]);
    tree.frame(0);
    tree.frame(1);
    assert_eq!(click_at(&mut tree, 60.0), [Sent::Click(0)]);
}

/// The keys of the rows with where their tops are seen, and how much of them is there.
fn seen(tree: &Tree<Sent>) -> Vec<(u64, f32, f32)> {
    let rows = tree.states.values().find_map(|state| state.list.as_ref()).unwrap().rows.values();
    let all = rows.map(|row| (row, "row")).chain(tree.ghosts.iter().map(|ghost| (&ghost.element, "ghost")));
    all.map(|(row, _)| (row.view.key.unwrap(), row.rect.top + tree.shift(row), tree.appeared(row))).collect()
}

#[test]
fn rows_slide_together_when_one_is_pushed_away() {
    let ms = |ms: i64| ms * NANOS_PER_MS;
    let mut tree = tree((200.0, 100.0), movable(&[0, 1, 2, 3], 0));
    tree.theme.reduce_motion = false;
    tree.frame(0);
    // A hand that isn't quite still still clicks.
    tree.pointer_moved(20.0, 50.0);
    tree.pointer_down();
    tree.pointer_moved(23.0, 50.0);
    tree.pointer_up();
    assert_eq!(tree.take_messages(), [Sent::Click(1)]);
    // Pushed a little and back, nothing happens.
    tree.pointer_down();
    tree.pointer_moved(50.0, 50.0);
    assert_eq!(tree.swiped(tree.states.values().find_map(|state| state.list.as_ref()).unwrap().rows[&1].id), 23.0);
    tree.pointer_moved(10.0, 50.0);
    tree.pointer_moved(27.0, 50.0);
    tree.pointer_moved(20.0, 50.0);
    std::thread::sleep(std::time::Duration::from_millis(45));
    tree.pointer_up();
    (1..30).for_each(|i| _ = tree.frame(ms(i * 16)));
    assert!(tree.take_messages().is_empty() && !tree.frame(ms(500)));
    // Past the middle it is gone, even while it is held.
    tree.pointer_down();
    tree.pointer_moved(130.0, 50.0);
    assert_eq!(tree.take_messages(), [Sent::Click(101)]);
    tree.show(row(vec![movable(&[0, 2, 3], 1)]).fill());
    tree.pointer_up();
    assert!(tree.take_messages().is_empty(), "and that is all");
    assert_eq!(seen(&tree), [(0, 0.0, 1.0), (2, 80.0, 1.0), (3, 100.0, 1.0), (1, 40.0, 1.0)], "the last comes in from below the edge");
    tree.frame(ms(516));
    tree.frame(ms(600));
    let on_the_way = seen(&tree);
    assert!((41.0..79.0).contains(&on_the_way[1].1) && (81.0..99.0).contains(&on_the_way[2].1) && (0.1..0.9).contains(&on_the_way[3].2), "{on_the_way:?}");
    (38..100).for_each(|i| _ = tree.frame(ms(i * 16)));
    assert_eq!(seen(&tree), [(0, 0.0, 1.0), (2, 40.0, 1.0), (3, 80.0, 1.0)]);
    // One that is added fades in where it is.
    tree.show(row(vec![movable(&[0, 5, 2, 3], 2)]).fill());
    assert_eq!(seen(&tree), [(0, 0.0, 1.0), (5, 40.0, 0.0), (2, 40.0, 1.0)]);
}

#[test]
fn a_long_press_is_not_a_click() {
    let mut tree = tree((300.0, 100.0), press_me().on_hold(Sent::Click(7)));
    tree.pointer_moved(20.0, 20.0);
    tree.pointer_down();
    assert!(tree.frame(0) && tree.frame(499 * NANOS_PER_MS));
    tree.pointer_up();
    assert_eq!(tree.take_messages(), [Sent::Click(1)]);
    tree.pointer_down();
    tree.frame(1_000 * NANOS_PER_MS);
    tree.frame(1_500 * NANOS_PER_MS);
    tree.pointer_up();
    assert_eq!(tree.take_messages(), [Sent::Click(7)]);
}

#[test]
fn a_switch_slides_and_its_row_toggles_it() {
    let line = |on: bool| row(vec![crate::components::switch(on)]).fill_width().height(56.0).on_click(Sent::Click(usize::from(!on)));
    let mut tree = tree((300.0, 56.0), line(false));
    let place = |tree: &Tree<Sent>| tree.states.values().find_map(|s| s.switch.as_ref()).map(|[at, size]| (at.value(), size.value()));
    tree.frame(0);
    assert_eq!(place(&tree), Some((8.0, 16.0)));
    tree.pointer_moved(250.0, 20.0);
    tree.pointer_down();
    tree.pointer_up();
    assert_eq!(tree.take_messages(), [Sent::Click(1)]);
    tree.show(row(vec![line(true)]).fill());
    (1..4).for_each(|i| _ = tree.frame(i * 16 * NANOS_PER_MS));
    let (at, size) = place(&tree).unwrap();
    assert!(8.0 < at && at < 24.0 && 16.0 < size && size < 24.0, "{at} {size}");
    (4..100).for_each(|i| _ = tree.frame(i * 16 * NANOS_PER_MS));
    assert_eq!(place(&tree), Some((24.0, 24.0)));
}

fn wrapping_field(value: &str) -> View<Sent> {
    let input = crate::view::Input {
        value: value.into(),
        placeholder: "".into(),
        kind: crate::text::BODY_LARGE,
        color: DARK.on_surface,
        quiet: DARK.on_surface,
        accent: DARK.accent,
        on_change: Rc::new(|text: String| Sent::Click(text.len())),
        on_submit: None,
        on_blur: Some(Sent::Done),
        focus: true,
        center: true,
        wrap: true,
        secret: false,
    };
    View::new(Kind::Input(input)).fill_width()
}

#[test]
fn a_password_shows_as_dots_and_is_not_copied() {
    let field = |secret| {
        let mut input = components::input("e\u{301}\u{1f3b5}x".into(), "".into(), &DARK, |text| Sent::Click(text.len()), None);
        (input.secret, input.focus) = (secret, true);
        View::new(Kind::Input(input)).fill_width()
    };
    let mut open = tree((200.0, 50.0), field(false));
    open.edit(Edit::SelectAll, false);
    assert!(open.selected_text().is_some());
    let mut hidden = tree((200.0, 50.0), field(true));
    hidden.edit(Edit::SelectAll, false);
    assert_eq!(hidden.selected_text(), None);
    // Its places are those of the text: a press on the second dot of the note is one before the note.
    hidden.edit(Edit::End, false);
    let end = hidden.cursor_area().unwrap().left;
    hidden.edit(Edit::Left, false);
    let dot = end - hidden.cursor_area().unwrap().left;
    hidden.edit(Edit::Left, false);
    assert!((end - hidden.cursor_area().unwrap().left - 3.0 * dot).abs() < 1.5);
    hidden.type_text("ab");
    assert_eq!(hidden.take_messages(), [Sent::Click("e\u{301}ab\u{1f3b5}x".len())]);
}

#[test]
fn something_modal_keeps_the_keyboard_and_goes_away_slowly() {
    let sheet = |there: bool| {
        let inside = column(vec![wrapping_field("one two three four five six"), press_me()]).modal().height(100.0).fill_width();
        let sheet = inside.appear(How::Rise, PLACEMENT, PLACEMENT).key(1);
        let mut children = vec![button("Behind", None, false, true, &DARK, Sent::Click(2))];
        children.extend(there.then_some(sheet));
        column(children).fill()
    };
    let mut tree = tree((100.0, 300.0), sheet(false));
    tree.theme.reduce_motion = false;
    tree.key_down(Key::Tab);
    tree.show(row(vec![sheet(true)]).fill());
    assert!(tree.typing(), "a field that asks for the keyboard gets it");
    // Longer than its line, the text takes several, and a press on the third is a place in the third.
    let line = crate::text::BODY_LARGE.line;
    let id = tree.focused.unwrap();
    assert!(tree.find(id).unwrap().0.rect.height() > 2.0 * line);
    tree.key_down(Key::Tab);
    assert_eq!(tree.take_messages(), [Sent::Done]);
    tree.key_down(Key::Tab);
    assert_eq!(tree.focused, Some(id), "only what is in the sheet takes turns");

    let top = |tree: &Tree<Sent>, ghost: bool| {
        let (element, parent) = if ghost { (&tree.ghosts[0].element, tree.ghosts[0].parent) } else { (&tree.root.as_ref().unwrap().children[0].children[1], Place::default()) };
        tree.place(element, parent).y
    };
    let start = top(&tree, false);
    let mut now = 0;
    let mut run = |tree: &mut Tree<Sent>, ms| (0..ms / 10).fold(true, |_, _| { now += 10 * NANOS_PER_MS; tree.frame(now) });
    run(&mut tree, 100);
    let on_the_way = top(&tree, false);
    run(&mut tree, 2_000);
    let there = top(&tree, false);
    assert!(start > on_the_way && on_the_way > there && start - there == 100.0, "{start} {on_the_way} {there}");
    tree.show(row(vec![sheet(false)]).fill());
    assert!(!tree.typing() && top(&tree, true) == there);
    run(&mut tree, 100);
    assert!(top(&tree, true) > there);
    run(&mut tree, 2_000);
    assert!(tree.ghosts.is_empty() && tree.states.len() < 4, "{}", tree.states.len());
}
