// SPDX-License-Identifier: AGPL-3.0-or-later
//! What screen readers get to know of the window, and what they can do in it. Boxes that only arrange things are left
//! out; a control speaks for the texts in it.

use std::collections::HashMap;
use std::rc::Rc;

use accesskit::{Action, ActionData, ActionRequest, Live, Node, NodeId, Rect as Area, Role as Kin, TextPosition, TextSelection, Toggled, TreeId, TreeInfo, TreeUpdate};
use skia_safe::Rect;
use unicode_segmentation::UnicodeSegmentation;

use super::{Element, Id, Place, Tree, child_id};
use crate::view::{Kind, Role};

/// The window. No element has this number: theirs are hashes, and the outermost one, 0, only holds the others.
const WINDOW: NodeId = NodeId(1);
/// A screen reader scrolls by this much of what is in view.
const SCROLL: f32 = 0.8;

/// What the screen reader knows already.
#[derive(Default)]
pub(super) struct Told {
    nodes: HashMap<NodeId, Node>,
    focus: Option<NodeId>,
}

/// The nodes on the way from the outermost element to the one being looked at.
struct Telling {
    /// In a control, only the controls in it are told apart from it.
    in_control: bool,
    nodes: Vec<(NodeId, Node)>,
    /// Two elements with one key would be one node with two parents.
    seen: std::collections::HashSet<NodeId>,
}

impl Telling {
    fn add(&mut self, parent: &mut Vec<NodeId>, id: Id, node: Node) {
        if self.seen.insert(NodeId(id)) {
            parent.push(NodeId(id));
            self.nodes.push((NodeId(id), node));
        }
    }
}

fn area(rect: Rect) -> Area {
    Area { x0: rect.left as f64, y0: rect.top as f64, x1: rect.right as f64, y1: rect.bottom as f64 }
}

fn text_id(input: Id) -> Id {
    child_id(input, None, 0)
}

impl<M: Clone> Tree<M> {
    /// Everything on screen, for a screen reader that just came.
    pub fn tell_all(&mut self, title: &str) -> TreeUpdate {
        self.told = Some(Told::default());
        let mut update = self.tell(title).unwrap_or(TreeUpdate { nodes: Vec::new(), tree: None, tree_id: TreeId::ROOT, focus: WINDOW });
        update.tree = Some(TreeInfo::new(WINDOW));
        update
    }

    /// The screen reader went away.
    pub fn tell_no_more(&mut self) {
        self.told = None;
    }

    /// Whether a screen reader listens.
    pub fn is_told(&self) -> bool {
        self.told.is_some()
    }

    /// What is different from the last time, or None if nothing is.
    pub fn tell(&mut self, title: &str) -> Option<TreeUpdate> {
        self.told.as_ref()?;
        let mut telling = Telling { in_control: false, nodes: Vec::new(), seen: Default::default() };
        let mut children = Vec::new();
        let view = Rect::from_size(self.size);
        // What is behind a sheet can't be reached.
        let modal = self.modal().map(|(element, _)| element.id).and_then(|id| self.find(id));
        match (modal, &self.root) {
            (Some((element, place)), _) => self.tell_element(element, place, view, &mut children, &mut telling),
            (None, Some(root)) => self.tell_element(root, self.place(root, Place::default()), view, &mut children, &mut telling),
            (None, None) => {}
        }
        let mut window = Node::new(Kin::Window);
        window.set_label(title);
        window.set_bounds(area(view));
        window.set_children(children);
        telling.nodes.push((WINDOW, window));

        let focused = self.focused.map(|id| self.focused_part.map_or(id, |part| child_id(id, None, part)));
        let focus = focused.map(NodeId).filter(|id| telling.seen.contains(id)).unwrap_or(WINDOW);
        let told = self.told.as_mut()?;
        let all: HashMap<NodeId, Node> = telling.nodes.iter().cloned().collect();
        let nodes: Vec<_> = telling.nodes.into_iter().filter(|(id, node)| told.nodes.get(id) != Some(node)).collect();
        if nodes.is_empty() && told.focus == Some(focus) {
            return None;
        }
        *told = Told { nodes: all, focus: Some(focus) };
        Some(TreeUpdate { nodes, tree: None, tree_id: TreeId::ROOT, focus })
    }

    /// `view` is the part of the window its surroundings leave to it.
    fn tell_element(&self, element: &Element<M>, place: Place, view: Rect, siblings: &mut Vec<NodeId>, telling: &mut Telling) {
        let bounds = Rect::from_xywh(place.x, place.y, element.rect.width() * place.scale, element.rect.height() * place.scale);
        let view_of = &element.view;
        let mut inner = view;
        let clips = matches!(view_of.kind, Kind::Lazy(_) | Kind::Strip { .. });
        let mut seen = view;
        let in_view = seen.intersect(bounds);
        if clips {
            if !in_view {
                return;
            }
            inner = seen;
        }
        let is_control = view_of.on_click.is_some() || matches!(view_of.role, Role::Button | Role::Tab | Role::Switch);
        let speaks = in_view && (!telling.in_control || is_control || matches!(view_of.kind, Kind::Slider(_) | Kind::Input(_)));
        let mut node = speaks.then(|| self.node(element)).flatten();
        let mut children = Vec::new();
        if let Kind::Widget(widget) = &view_of.kind {
            for part in widget.borrow().parts() {
                let mut node = Node::new(if part.can_press { Kin::Button } else { Kin::Label });
                if part.can_press {
                    node.set_label(&*part.name);
                    node.add_action(Action::Click);
                    node.add_action(Action::Focus);
                } else {
                    node.set_value(&*part.name);
                }
                node.set_bounds(area(part.area.with_offset((place.x, place.y))));
                telling.add(if view_of.name.is_some() { &mut children } else { siblings }, child_id(element.id, None, part.index), node);
            }
        }
        if let (Kind::Input(_), Some(node)) = (&view_of.kind, &mut node) {
            self.tell_text(element, bounds, node, &mut children, telling);
        }
        let place = self.inside(element, place);
        let within = if node.is_some() { &mut children } else { &mut *siblings };
        let before = telling.in_control;
        telling.in_control |= is_control && node.is_some();
        for child in self.children(element) {
            self.tell_element(child, self.place(child, place), inner, within, telling);
        }
        telling.in_control = before;
        if let Some(mut node) = node {
            node.set_bounds(area(bounds));
            node.set_children(children);
            telling.add(siblings, element.id, node);
        }
    }

    /// What the element is to a screen reader, or None if it only holds others.
    fn node(&self, element: &Element<M>) -> Option<Node> {
        let view = &element.view;
        let mut node = Node::new(match (&view.kind, view.role) {
            (Kind::Slider(_), _) => Kin::Slider,
            (Kind::Input(input), _) => if input.secret { Kin::PasswordInput } else { Kin::TextInput },
            (Kind::Text { text, .. }, _) if view.on_click.is_none() => {
                if text.trim().is_empty() {
                    return None;
                }
                let mut node = Node::new(Kin::Label);
                node.set_value(&**text);
                if view.more.as_ref().is_some_and(|more| more.announced) {
                    node.set_live(Live::Polite);
                }
                return Some(node);
            }
            (_, Role::Switch) => Kin::Switch,
            (_, Role::Tab) => Kin::Tab,
            (_, Role::Button) => Kin::Button,
            _ if view.on_click.is_some() => Kin::Button,
            (Kind::Spinner { .. } | Kind::Loading { .. }, _) => Kin::ProgressIndicator,
            (Kind::Lazy(_) | Kind::Strip { .. }, _) => Kin::ScrollView,
            _ if view.modal => Kin::Dialog,
            (_, Role::Image) => Kin::Image,
            (_, Role::Text) => {
                let mut node = Node::new(Kin::Label);
                node.set_value(&**view.name.as_ref()?);
                return Some(node);
            }
            _ if view.name.is_some() => Kin::Group,
            _ => return None,
        });
        if view.modal {
            node.set_modal();
        }
        if !view.enabled {
            node.set_disabled();
        }
        let mut texts = Vec::new();
        if view.on_click.is_some() || !matches!(view.role, Role::None) {
            words(element, &mut texts);
        }
        match &view.name {
            Some(name) => {
                node.set_label(&**name);
                texts.retain(|text| text != name);
                if !texts.is_empty() {
                    node.set_description(texts.join(", "));
                }
            }
            None if !texts.is_empty() => node.set_label(texts.join(", ")),
            None => {}
        }
        match view.role {
            Role::Switch => node.set_toggled(if view.selected { Toggled::True } else { Toggled::False }),
            Role::Tab => node.set_selected(view.selected),
            _ if view.selected => node.set_selected(true),
            _ => {}
        }
        if view.on_click.is_some() {
            node.add_action(Action::Click);
            node.add_action(Action::Focus);
        }
        if view.more.as_ref().is_some_and(|more| more.on_hold.is_some()) {
            node.add_action(Action::ShowContextMenu);
        }
        match &view.kind {
            Kind::Slider(slider) => {
                node.set_numeric_value((slider.value * 100.0).round() as f64);
                node.set_min_numeric_value(0.0);
                node.set_max_numeric_value(100.0);
                node.set_numeric_value_step((slider.step().unwrap_or(super::input::STEP) * 100.0) as f64);
                for action in [Action::Focus, Action::Increment, Action::Decrement, Action::SetValue] {
                    node.add_action(action);
                }
            }
            Kind::Input(input) => {
                node.set_placeholder(&*input.placeholder);
                for action in [Action::Focus, Action::SetValue] {
                    node.add_action(action);
                }
            }
            Kind::Lazy(_) => {
                let list = self.list(element.id)?;
                if list.first > 0 || list.offset > 0 {
                    node.add_action(Action::ScrollUp);
                }
                if !list.at_end {
                    node.add_action(Action::ScrollDown);
                }
            }
            Kind::Strip { .. } => {
                // One that fits is not worth a word.
                let strip = self.strip(element.id).filter(|strip| strip.most() > 0.0)?;
                if strip.offset > 0.0 {
                    node.add_action(Action::ScrollLeft);
                }
                if strip.offset < strip.most() {
                    node.add_action(Action::ScrollRight);
                }
            }
            _ => {}
        }
        Some(node)
    }

    /// What is typed in an input, letter by letter, so that moving the cursor can be read out.
    fn tell_text(&self, input: &Element<M>, bounds: Rect, node: &mut Node, children: &mut Vec<NodeId>, telling: &mut Telling) {
        let Kind::Input(about) = &input.view.kind else { return };
        let typed = self.states.get(&input.id).and_then(|state| state.typed.as_ref());
        let plain = typed.map_or(&*about.value, |typed| typed.text());
        let letters = plain.graphemes(true).count();
        let text = if about.secret { "•".repeat(letters) } else { plain.to_owned() };
        let mut run = Node::new(Kin::TextRun);
        run.set_character_lengths(text.graphemes(true).map(|letter| letter.len().min(u8::MAX as usize) as u8).collect::<Vec<_>>());
        if !about.secret {
            let starts = plain.unicode_word_indices().map(|(at, _)| plain[..at].graphemes(true).count());
            run.set_word_starts(starts.map_while(|start| u8::try_from(start).ok()).collect::<Vec<_>>());
        }
        run.set_bounds(area(bounds));
        let run_id = text_id(input.id);
        if let Some(typed) = typed {
            let at = |byte: usize| TextPosition { node: NodeId(run_id), character_index: plain[..byte].graphemes(true).count() };
            let (anchor, cursor) = typed.ends();
            node.set_text_selection(TextSelection { anchor: at(anchor), focus: at(cursor) });
        }
        node.set_value(&*text);
        run.set_value(text);
        telling.add(children, run_id, run);
    }

    /// Presses the first control that has this name, or whose name starts with it and a comma. False if none is in view.
    pub fn press(&mut self, name: &str) -> bool {
        let mut found = None;
        self.visit(&mut |element, _| {
            if found.is_none() && element.view.on_click.is_some() && element.view.enabled {
                let node = self.node(element);
                let label = node.as_ref().and_then(Node::label).unwrap_or_default();
                if label.strip_prefix(name).is_some_and(|rest| rest.is_empty() || rest.starts_with(',')) {
                    found = element.view.on_click.clone();
                }
            }
        });
        let pressed = found.is_some();
        self.messages.extend(found);
        pressed
    }

    /// Does what the screen reader asks for.
    pub fn asked(&mut self, request: &ActionRequest) {
        let target = request.target_node.0;
        if let Some((widget, part)) = self.part(target) {
            match request.action {
                Action::Click => self.activate(widget, part),
                Action::Focus => self.focus_with_key(widget, Some(part)),
                _ => {}
            }
            return;
        }
        let Some((element, _)) = self.find(target).filter(|(element, _)| element.view.enabled) else { return };
        let (width, height) = (element.rect.width() * SCROLL, element.rect.height() * SCROLL);
        match (request.action, &request.data, &element.view.kind) {
            (Action::Focus, ..) | (Action::Click, _, Kind::Input(_) | Kind::Slider(_)) => self.focus_with_key(target, None),
            (Action::Blur, ..) => self.set_focus(None),
            (Action::Click, ..) => {
                let message = element.view.on_click.clone();
                self.messages.extend(message);
            }
            (Action::ShowContextMenu, ..) => {
                let message = element.view.more.as_ref().and_then(|more| more.on_hold.clone());
                self.messages.extend(message);
            }
            (Action::Increment | Action::Decrement, _, Kind::Slider(slider)) => {
                let by = slider.step().unwrap_or(super::input::STEP);
                let value = slider.value + if request.action == Action::Increment { by } else { -by };
                self.set_slider(target, value);
            }
            (Action::SetValue, Some(ActionData::NumericValue(value)), Kind::Slider(_)) => self.set_slider(target, *value as f32 / 100.0),
            (Action::SetValue, Some(ActionData::Value(text)), Kind::Input(_)) => {
                self.focus_with_key(target, None);
                self.edit(super::Edit::SelectAll, false);
                self.type_text(text);
            }
            (Action::ScrollUp, ..) => self.scroll(target, -height),
            (Action::ScrollDown, ..) => self.scroll(target, height),
            (Action::ScrollLeft, ..) => self.scroll(target, -width),
            (Action::ScrollRight, ..) => self.scroll(target, width),
            (Action::ScrollIntoView, ..) => self.bring_into_view(target),
            _ => {}
        }
    }

    /// The widget with a part of this number, and which part it is.
    fn part(&self, id: Id) -> Option<(Id, usize)> {
        let mut found = None;
        self.visit(&mut |element, _| {
            if let Kind::Widget(widget) = &element.view.kind {
                let part = widget.borrow().parts().iter().map(|part| part.index).find(|part| child_id(element.id, None, *part) == id);
                found = found.or(part.map(|part| (element.id, part)));
            }
        });
        found
    }
}

/// What is written in a control, without the controls in it.
fn words<M>(element: &Element<M>, found: &mut Vec<Rc<str>>) {
    if let Kind::Text { text, .. } = &element.view.kind
        && !text.trim().is_empty()
    {
        found.push(text.clone());
    }
    for child in element.children.iter().filter(|child| child.view.on_click.is_none()) {
        match &child.view.name {
            Some(name) if matches!(child.view.role, Role::Text | Role::Image) => found.push(name.clone()),
            _ => words(child, found),
        }
    }
}

#[cfg(test)]
mod tests {
    use accesskit_consumer::{NodeRef, Tree as Reader, TreeChangeHandler, common_filter};

    use super::*;
    use crate::components::{button, slider};
    use crate::glass::Quality;
    use crate::theme::{DARK, DEFAULT_PALETTE};
    use crate::tree::{Key, Theme};
    use crate::view::{Lazy, Part, Stage, View, Widget, column, row, text};

    #[derive(Clone, Debug, PartialEq)]
    enum Sent {
        Press(usize),
        Value(f32),
        Text(String),
        Done,
    }

    struct Nothing;

    impl TreeChangeHandler for Nothing {
        fn node_added(&mut self, _: &NodeRef) {}
        fn node_updated(&mut self, _: &NodeRef, _: &NodeRef) {}
        fn focus_moved(&mut self, _: Option<&NodeRef>, _: Option<&NodeRef>) {}
        fn node_removed(&mut self, _: &NodeRef) {}
    }

    fn tree(size: (f32, f32), view: View<Sent>) -> Tree<Sent> {
        let theme = Theme { colors: DARK, palette: DEFAULT_PALETTE, quality: Quality::Off, reduce_motion: true, scale: 1.0 };
        let mut tree = Tree::new(theme, size);
        tree.show(row(vec![view]).fill());
        tree
    }

    /// What a screen reader finds, one line for each thing. The library refuses trees that don't hold together.
    fn read(reader: &Reader) -> Vec<String> {
        fn walk(node: NodeRef, found: &mut Vec<String>) {
            let words = node.label().or_else(|| node.value()).unwrap_or_default();
            found.push(format!("{:?} {words}{}", node.role(), if node.is_focused() { " *" } else { "" }));
            node.filtered_children(common_filter).for_each(|child| walk(child, found));
        }
        let mut found = Vec::new();
        walk(reader.state().root(), &mut found);
        found
    }

    fn id_of(tree: &mut Tree<Sent>, words: &str) -> NodeId {
        let nodes = tree.tell_all("blossom").nodes;
        nodes.iter().find(|(_, node)| node.label() == Some(words) || node.value() == Some(words)).unwrap_or_else(|| panic!("no {words}: {nodes:?}")).0
    }

    fn ask(tree: &mut Tree<Sent>, words: &str, action: Action, data: Option<ActionData>) -> Vec<Sent> {
        let target_node = id_of(tree, words);
        tree.asked(&ActionRequest { action, target_tree: TreeId::ROOT, target_node, data });
        tree.take_messages()
    }

    fn press(i: usize) -> View<Sent> {
        button(format!("Row {i}"), None, false, true, &DARK, Sent::Press(i)).height(50.0)
    }

    fn rows(count: usize) -> View<Sent> {
        View::new(Kind::Lazy(Lazy { version: 0, gap: 0.0, end: 40.0, bar: None, count: Rc::new(move |_| count), row: Rc::new(|_, i| press(i)) })).fill_width().weight(1.0)
    }

    #[test]
    fn a_control_speaks_for_its_texts_and_the_rest_stands_alone() {
        let title = || text("Song", crate::text::BODY_LARGE, DARK.on_surface);
        let card = column(vec![title(), row(vec![text("Artist", crate::text::BODY_LARGE, DARK.on_surface), press(7)])]).on_click(Sent::Press(1));
        let view = column(vec![title(), card, press(8).enabled(false), slider("Volume", 0.5, Sent::Value, Some(Sent::Done))]).width(300.0);
        let mut tree = tree((300.0, 400.0), view);
        let mut reader = Reader::new(tree.tell_all("blossom"), true);
        let words = ["Window blossom *", "Label Song", "Button Song, Artist", "Button Row 7", "Button Row 8", "Slider Volume"];
        assert_eq!(read(&reader), words);
        assert!(tree.tell("blossom").is_none(), "nothing is new");
        tree.key_down(Key::Tab);
        let update = tree.tell("blossom").unwrap();
        assert!(update.nodes.is_empty(), "only the focus moved: {:?}", update.nodes);
        reader.update_and_process_changes(update, &mut Nothing);
        assert_eq!(read(&reader)[2], "Button Song, Artist *");

        assert_eq!(ask(&mut tree, "Song, Artist", Action::Click, None), [Sent::Press(1)]);
        assert_eq!(ask(&mut tree, "Row 8", Action::Click, None), [], "it is disabled");
        assert_eq!(ask(&mut tree, "Volume", Action::Decrement, None), [Sent::Value(0.45), Sent::Done]);
        assert_eq!(ask(&mut tree, "Volume", Action::SetValue, Some(ActionData::NumericValue(30.0))), [Sent::Value(0.3), Sent::Done]);
    }

    #[test]
    fn typing_can_be_followed_and_done() {
        let input = crate::view::Input {
            value: "déjà vu".into(),
            placeholder: "Search".into(),
            kind: crate::text::BODY_LARGE,
            color: DARK.on_surface,
            quiet: DARK.on_surface,
            accent: DARK.accent,
            on_change: Rc::new(Sent::Text),
            on_submit: None,
            on_blur: None,
            focus: true,
            center: false,
            wrap: false,
            secret: false,
        };
        let mut tree = tree((300.0, 100.0), View::new(Kind::Input(input)).fill_width().role(Role::Text, "Find"));
        tree.edit(super::super::Edit::WordLeft, false);
        let reader = Reader::new(tree.tell_all("blossom"), true);
        let field = reader.state().focus().unwrap();
        assert_eq!((field.role(), field.label(), field.value()), (Kin::TextInput, Some("Find".into()), Some("déjà vu".into())));
        assert_eq!(field.text_selection_focus().unwrap().to_global_usv_index(), 5);
        assert_eq!(ask(&mut tree, "Find", Action::SetValue, Some(ActionData::Value("new".into()))), [Sent::Text("new".into())]);
    }

    #[test]
    fn tab_and_screen_readers_reach_rows_out_of_view() {
        let mut tree = tree((300.0, 240.0), column(vec![press(100), rows(50), press(200)]).fill());
        let in_view = |tree: &Tree<Sent>| {
            let (element, place) = tree.find(tree.focused.unwrap()).unwrap();
            let bottom = if element.view.name.as_deref().is_some_and(|name| name.ends_with("00")) { 240.0 } else { 150.0 };
            place.y >= 0.0 && place.y + element.rect.height() <= bottom
        };
        let mut order = Vec::new();
        for _ in 0..52 {
            assert!(tree.key_down(Key::Tab));
            tree.key_down(Key::Enter);
            tree.key_up(Key::Enter);
            order.extend(tree.take_messages());
            assert!(in_view(&tree), "{:?}", order.last());
        }
        let all: Vec<Sent> = [100].into_iter().chain(0..50).chain([200]).map(Sent::Press).collect();
        assert_eq!(order, all);
        // And back again.
        order.clear();
        for _ in 0..51 {
            tree.key_down(Key::BackTab);
            tree.key_down(Key::Enter);
            tree.key_up(Key::Enter);
            order.extend(tree.take_messages());
        }
        assert!(order.iter().eq(all.iter().rev().skip(1)), "{order:?}");
        let list = tree.tell_all("blossom").nodes.into_iter().find(|(_, node)| node.role() == Kin::ScrollView).unwrap();
        assert!(!list.1.supports_action(Action::ScrollUp));
        tree.asked(&ActionRequest { action: Action::ScrollDown, target_tree: TreeId::ROOT, target_node: list.0, data: None });
        let words = read(&Reader::new(tree.tell_all("blossom"), true));
        assert!(!words.contains(&"Button Row 0".into()) && words.contains(&"Button Row 3".into()), "{words:?}");
    }

    /// Three lines of 20 pixels.
    #[derive(Default)]
    struct Lines(Option<usize>);

    impl Widget<Sent> for Lines {
        fn frame(&mut self, _: &Stage) -> bool {
            false
        }
        fn draw(&self, _: &skia_safe::Canvas) {}
        fn hover(&mut self, _: Option<skia_safe::Point>) {}
        fn press(&mut self) {}
        fn release(&mut self) -> Option<Sent> {
            None
        }
        fn parts(&self) -> Vec<Part> {
            (0..3).map(|i| Part { index: i, area: Rect::from_xywh(0.0, i as f32 * 20.0, 100.0, 20.0), name: format!("Line {i}").into(), can_press: i != 1 }).collect()
        }
        fn focus(&mut self, part: Option<usize>) {
            self.0 = part;
        }
        fn activate(&mut self, part: usize) -> Option<Sent> {
            Some(Sent::Press(part))
        }
        fn can_scroll(&self, _: bool) -> bool {
            false
        }
        fn scroll(&mut self, _: f32) {}
    }

    #[test]
    fn the_parts_of_a_widget_are_controls_of_their_own() {
        let lines = Rc::new(std::cell::RefCell::new(Lines::default()));
        let mut tree = tree((300.0, 200.0), column(vec![press(9), View::new(Kind::Widget(lines.clone())).size(100.0, 60.0)]));
        for part in [None, Some(0), Some(2), None] {
            tree.key_down(Key::Tab);
            assert_eq!(lines.borrow().0, part);
        }
        tree.key_down(Key::BackTab);
        assert_eq!(read(&Reader::new(tree.tell_all("blossom"), true)), ["Window blossom", "Button Row 9", "Button Line 0", "Label Line 1", "Button Line 2 *"]);
        tree.key_down(Key::Space);
        tree.key_up(Key::Space);
        assert_eq!(tree.take_messages(), [Sent::Press(2)]);
        assert_eq!(ask(&mut tree, "Line 0", Action::Click, None), [Sent::Press(0)]);
        ask(&mut tree, "Line 0", Action::Focus, None);
        assert_eq!(lines.borrow().0, Some(0));
    }

    #[test]
    fn only_a_sheet_can_be_read_while_it_is_there() {
        let sheet = column(vec![press(3)]).modal().role(Role::None, "Sheet");
        let tree = &mut tree((300.0, 200.0), column(vec![press(1), sheet]));
        assert_eq!(read(&Reader::new(tree.tell_all("blossom"), true)), ["Window blossom *", "Dialog Sheet", "Button Row 3"]);
    }

    #[test]
    fn a_message_is_said_by_itself() {
        let label = |words: &str| text(words, crate::text::BODY_LARGE, DARK.on_surface);
        let mut tree = tree((300.0, 200.0), column(vec![label("Couldn't play it").announced(), label("Home")]));
        let live = |tree: &mut Tree<Sent>, words: &str| {
            let id = id_of(tree, words);
            tree.tell_all("blossom").nodes.into_iter().find(|(other, _)| *other == id).unwrap().1.live()
        };
        assert_eq!((live(&mut tree, "Couldn't play it"), live(&mut tree, "Home")), (Some(Live::Polite), None));
    }

    #[test]
    fn a_script_presses_by_name() {
        let title = text("Song 1", crate::text::BODY_LARGE, DARK.on_surface);
        let card = column(vec![title, text("Artist", crate::text::BODY_LARGE, DARK.on_surface)]).on_click(Sent::Press(1));
        let mut tree = tree((300.0, 200.0), column(vec![press(10), press(8).enabled(false), card]));
        assert!(tree.press("Song 1"), "the title is enough");
        assert!(!tree.press("Row 1"), "but not half of a word");
        assert!(!tree.press("Row 8"), "it is disabled");
        assert_eq!(tree.take_messages(), [Sent::Press(1)]);
    }
}
