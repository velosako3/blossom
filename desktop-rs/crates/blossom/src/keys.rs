// SPDX-License-Identifier: AGPL-3.0-or-later
//! What the keys do. Combinations with Ctrl come first, then what has the keyboard, then the app's single keys.

use blossom_shell::model::Message;
use blossom_ui::tree::{Edit, Key as Control, Tree};
use winit::event::KeyEvent;
use winit::keyboard::{Key, KeyCode, ModifiersState, NamedKey, PhysicalKey};

use crate::app::App;

/// The text the clipboard holds, for the text field.
pub trait Clipboard {
    fn copy(&mut self, text: &str);
    fn paste(&mut self) -> Option<String>;
}

/// The Latin letter on a key: with a Cyrillic layout, Ctrl+С has to copy as well.
fn letter(event: &KeyEvent) -> Option<char> {
    if let Key::Character(text) = &event.logical_key
        && let Some(c) = text.chars().next().filter(char::is_ascii)
    {
        return Some(c.to_ascii_lowercase());
    }
    let PhysicalKey::Code(code) = event.physical_key else { return None };
    Some(match code {
        KeyCode::KeyA => 'a',
        KeyCode::KeyC => 'c',
        KeyCode::KeyF => 'f',
        KeyCode::KeyV => 'v',
        KeyCode::KeyX => 'x',
        KeyCode::KeyY => 'y',
        KeyCode::KeyZ => 'z',
        KeyCode::Comma => ',',
        _ => return None,
    })
}

fn control(key: NamedKey, shift: bool) -> Option<Control> {
    Some(match key {
        NamedKey::Tab => if shift { Control::BackTab } else { Control::Tab },
        NamedKey::Enter => Control::Enter,
        NamedKey::Space => Control::Space,
        NamedKey::ArrowLeft => Control::Left,
        NamedKey::ArrowRight => Control::Right,
        NamedKey::ArrowUp => Control::Up,
        NamedKey::ArrowDown => Control::Down,
        NamedKey::Delete | NamedKey::Backspace => Control::Delete,
        _ => return None,
    })
}

pub fn pressed(event: &KeyEvent, held: ModifiersState, tree: &mut Tree<Message>, app: &mut App, clipboard: &mut dyn Clipboard) {
    // Ctrl and Alt together are AltGr, which types.
    let (ctrl, shift) = (held.control_key() && !held.alt_key(), held.shift_key());
    let named = if let Key::Named(key) = event.logical_key { Some(key) } else { None };
    if ctrl && !event.repeat {
        match (named, letter(event)) {
            (Some(NamedKey::ArrowLeft), _) if !tree.typing() => return app.message(Message::Previous),
            (Some(NamedKey::ArrowRight), _) if !tree.typing() => return app.message(Message::Next),
            (None, Some('f')) => return app.open_search(),
            (None, Some(',')) => return app.message(Message::Go(blossom_shell::model::Page::Settings)),
            _ => {}
        }
    }
    if tree.typing() && edited(event, named, ctrl, shift, tree, clipboard) {
        return;
    }
    if named == Some(NamedKey::Escape) {
        return app.escape();
    }
    if app.story_key(named, event.repeat) {
        return;
    }
    if ctrl || held.alt_key() || held.super_key() || named.and_then(|key| control(key, shift)).is_some_and(|key| tree.key_down(key)) || tree.typing() {
        return;
    }
    match named {
        Some(NamedKey::Space) if !event.repeat => app.message(Message::PlayPause),
        Some(NamedKey::ArrowLeft) => app.step(false),
        Some(NamedKey::ArrowRight) => app.step(true),
        _ => {}
    }
}

pub fn released(event: &KeyEvent, held: ModifiersState, tree: &mut Tree<Message>) {
    if let Key::Named(key) = event.logical_key
        && let Some(key) = control(key, held.shift_key())
    {
        tree.key_up(key);
    }
}

/// True if the key meant something to the text field.
fn edited(event: &KeyEvent, named: Option<NamedKey>, ctrl: bool, shift: bool, tree: &mut Tree<Message>, clipboard: &mut dyn Clipboard) -> bool {
    let mut paste = |tree: &mut Tree<Message>| {
        if let Some(text) = clipboard.paste() {
            tree.type_text(&text);
        }
    };
    if ctrl && named.is_none() {
        match letter(event) {
            Some('a') => tree.edit(Edit::SelectAll, false),
            Some('z') => tree.edit(if shift { Edit::Redo } else { Edit::Undo }, false),
            Some('y') => tree.edit(Edit::Redo, false),
            Some('v') => paste(tree),
            Some(key @ ('c' | 'x')) => {
                if let Some(text) = tree.selected_text() {
                    clipboard.copy(text);
                    if key == 'x' {
                        tree.edit(Edit::Delete, false);
                    }
                }
            }
            _ => return false,
        }
        return true;
    }
    let edit = match named {
        Some(NamedKey::ArrowLeft) => if ctrl { Edit::WordLeft } else { Edit::Left },
        Some(NamedKey::ArrowRight) => if ctrl { Edit::WordRight } else { Edit::Right },
        Some(NamedKey::Home | NamedKey::ArrowUp) => Edit::Start,
        Some(NamedKey::End | NamedKey::ArrowDown) => Edit::End,
        Some(NamedKey::Backspace) => if ctrl { Edit::BackspaceWord } else { Edit::Backspace },
        Some(NamedKey::Delete) => if ctrl { Edit::DeleteWord } else { Edit::Delete },
        Some(NamedKey::Insert) if shift => {
            paste(tree);
            return true;
        }
        Some(NamedKey::Insert) if ctrl => {
            if let Some(text) = tree.selected_text() {
                clipboard.copy(text);
            }
            return true;
        }
        Some(NamedKey::Enter | NamedKey::Tab | NamedKey::Escape) => return false,
        _ => {
            let Some(text) = event.text.as_ref().filter(|text| !ctrl && !text.chars().all(char::is_control)) else { return false };
            tree.type_text(text);
            return true;
        }
    };
    tree.edit(edit, shift);
    true
}
