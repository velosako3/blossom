// SPDX-License-Identifier: AGPL-3.0-or-later
//! Drawing the elements, with the calls Compose makes for the same modifiers.

use skia_safe::utils::shadow_utils;
use skia_safe::{BlendMode, BlurStyle, Canvas, Image, ImageInfo, M44, MaskFilter, Paint, Path, Point3, RRect, Rect, paint};

use super::marquee::Marquee;
use super::{Element, FindImage, Place, THUMB, Tree};
use crate::glass::{Quality, on_whole_pixels, rounded, sigma};
use crate::text::surface_props;
use crate::painter::{draw_artwork, draw_bars, draw_material_slider, draw_slider, draw_squares, draw_switch, switch_thumb};
use crate::motion::{Animated, Easing, NANOS_PER_MS};
use crate::color::Rgba;
use crate::view::{Elevation, How, Kind, Shadow, Slider};

/// `Modifier.verticalScroll` and the lazy lists cut rows off above and below, and this many dp to the sides.
const SIDE_ROOM: f32 = 30.0;

struct Scene<'a, M> {
    background: &'a dyn Fn(&Canvas),
    image: FindImage<'a>,
    /// What floating glass bends, with the place of its parent.
    page: Option<(&'a Element<M>, Place)>,
}

impl<M: Clone> Tree<M> {
    /// Draws what [`Tree::frame`] left. `background` fills the window, `image` finds a cover that has loaded.
    pub fn draw(&self, canvas: &Canvas, background: &dyn Fn(&Canvas), image: FindImage) {
        let kept = self.keep_background(canvas, background);
        let background = |canvas: &Canvas| match kept.as_ref().filter(|_| on_whole_pixels(canvas)) {
            Some(picture) => {
                let mut copy = Paint::default();
                copy.set_blend_mode(BlendMode::Src);
                canvas.draw_image(picture, (0, 0), Some(&copy));
            }
            None => background(canvas),
        };
        background(canvas);
        let Some(root) = &self.root else { return };
        let page = self.page(root, Place::default());
        let scene = Scene { background: &background, image, page };
        self.draw_element(canvas, root, Place::default(), &scene);
        for ghost in self.ghosts.iter().filter(|ghost| !self.alive.contains(&ghost.within)) {
            canvas.save();
            canvas.translate((ghost.parent.x, ghost.parent.y));
            self.draw_element(canvas, &ghost.element, ghost.parent, &scene);
            canvas.restore();
        }
    }

    /// Call once a frame has been drawn and shown.
    pub fn drawn(&mut self) {
        self.dirty = false;
    }

    fn page<'a>(&self, element: &'a Element<M>, parent: Place) -> Option<(&'a Element<M>, Place)> {
        if element.view.look.page {
            return Some((element, parent));
        }
        let place = self.place(element, parent);
        element.children.iter().find_map(|child| self.page(child, place))
    }

    /// Lets go of the pictures kept from frame to frame, for a window that isn't seen for a while.
    pub fn rest(&self) {
        self.background.take();
        self.visit(&mut |element, _| {
            if let Some(glass) = &element.glass {
                glass.rest();
            }
        });
    }

    /// The background as a picture, if there is glass to show it more than once. Drawing it takes seven passes over its
    /// whole area, copying it one.
    fn keep_background(&self, canvas: &Canvas, background: &dyn Fn(&Canvas)) -> Option<Image> {
        let mut kept = self.background.borrow_mut();
        let mut has_glass = false;
        self.visit(&mut |element, _| has_glass |= element.glass.is_some());
        if self.theme.quality == Quality::Off || !has_glass || !on_whole_pixels(canvas) {
            *kept = None;
            return None;
        }
        let size = (self.size.0.ceil() as i32, self.size.1.ceil() as i32);
        if kept.as_ref().is_none_or(|kept| (kept.width(), kept.height()) != size) {
            *kept = canvas.new_surface(&ImageInfo::new_n32_premul(size, None), Some(&surface_props()));
        }
        let surface = kept.as_mut()?;
        background(surface.canvas());
        Some(surface.image_snapshot())
    }

    fn draw_element(&self, canvas: &Canvas, element: &Element<M>, parent: Place, scene: &Scene<M>) {
        let look = &element.view.look;
        let place = self.place(element, parent);
        let (w, h) = (element.rect.width(), element.rect.height());
        let bounds = Rect::from_wh(w, h);
        let there = self.appeared(element);
        let (alpha, size) = match look.appear.map(|appear| appear.how) {
            Some(How::Fade) => (look.alpha * there.clamp(0.0, 1.0), 1.0),
            Some(how @ How::Pop) => (look.alpha * ((there - how.away()) / (1.0 - how.away())).clamp(0.0, 1.0), there),
            _ => (look.alpha, 1.0),
        };
        if alpha <= 0.0 {
            return;
        }
        canvas.save();
        canvas.translate((element.rect.left + self.swiped(element.id), element.rect.top + self.shift(element)));
        let scale = self.press_scale(element.id) * size;
        if scale != 1.0 {
            // One matrix, put together like Compose's: with a different order of additions, letters land a fraction of a
            // pixel off.
            let mut squeeze = M44::translate(w / 2.0, h / 2.0, 0.0);
            squeeze.pre_scale(scale, scale);
            squeeze.pre_translate(-w / 2.0, -h / 2.0, 0.0);
            canvas.concat_44(&squeeze);
        }
        let changes = || self.states.get(&element.id)?.appear.as_ref().map(Animated::running);
        if look.appear.is_some_and(|appear| appear.replaces) && changes() == Some(true) {
            // `AnimatedContent` clips from its first frame on.
            canvas.clip_rect(bounds, None, false);
        }
        if alpha < 1.0 {
            canvas.clip_rect(bounds, None, true);
            canvas.save_layer_alpha_f(bounds, alpha);
        }
        let radius = (look.radius.unwrap_or(0.0) * self.theme.scale).min(w.min(h) / 2.0);
        let shape = rounded(bounds, radius, look.top_only);
        if let Some(shadow) = look.shadow {
            self.draw_shadow(canvas, shape, shadow);
        }
        if let Some(elevation) = look.elevation {
            self.draw_elevation(canvas, shape, elevation);
        }
        match (&element.glass, look.glass) {
            (Some(glass), Some(panel)) => {
                let backdrop = |c: &Canvas| {
                    (scene.background)(c);
                    if let Some((page, parent)) = scene.page.filter(|_| panel.floating) {
                        c.save();
                        c.translate((parent.x, parent.y));
                        // Within its own backdrop the page has nothing floating over it.
                        self.draw_element(c, page, parent, &Scene { background: scene.background, image: scene.image, page: None });
                        c.restore();
                    }
                };
                glass.draw(canvas, (place.x, place.y), &backdrop, &|c| self.draw_content(c, element, place, scene));
            }
            _ if look.radius.is_some() => {
                canvas.save();
                canvas.clip_rrect(shape, None, true);
                self.draw_content(canvas, element, place, scene);
                canvas.restore();
            }
            _ => self.draw_content(canvas, element, place, scene),
        }
        if alpha < 1.0 {
            canvas.restore();
        }
        canvas.restore();
    }

    fn draw_content(&self, canvas: &Canvas, element: &Element<M>, place: Place, scene: &Scene<M>) {
        self.draw_inside(canvas, element, place, scene);
        let ripple = || Some((element.view.look.ripple?, self.states.get(&element.id)?.ripple.as_ref()?));
        if let Some((color, ripple)) = ripple() {
            ripple.draw(canvas, Rect::from_wh(element.rect.width(), element.rect.height()), color, self.theme.scale);
        }
    }

    fn draw_inside(&self, canvas: &Canvas, element: &Element<M>, place: Place, scene: &Scene<M>) {
        let bounds = Rect::from_wh(element.rect.width(), element.rect.height());
        if let Some(fill) = element.view.look.fill {
            let animated = self.states.get(&element.id).and_then(|s| s.fill.as_ref()).filter(|_| fill.animated);
            let color = animated.map_or_else(|| self.fill_target(element.id, fill), |fill| fill.value());
            if color.a > 0 {
                let mut paint = Paint::default();
                paint.set_anti_alias(true).set_color(color.skia());
                canvas.draw_rect(bounds, &paint);
            }
        }
        match &element.view.kind {
            Kind::Box => {}
            Kind::Text { .. } => {
                if let Some(label) = &element.label {
                    match self.states.get(&element.id).and_then(|state| state.marquee).filter(|_| element.view.look.marquee) {
                        Some(marquee) => {
                            canvas.save();
                            canvas.clip_rect(bounds, None, true);
                            let next = Marquee::next((label.width, bounds.width()));
                            for left in [-marquee.at, next - marquee.at] {
                                if left < bounds.width() && left + label.width > 0.0 {
                                    label.draw(canvas, left, 0.0);
                                }
                            }
                            canvas.restore();
                        }
                        None => label.draw(canvas, 0.0, 0.0),
                    }
                }
            }
            Kind::Icon { icon, size, tint } => self.icons.draw(canvas, icon, 0.0, 0.0, size * self.theme.scale, *tint),
            Kind::Artwork { url, icon_size } => {
                let image = url.as_ref().and_then(|url| (scene.image)(url, bounds.width().max(bounds.height()) as i32));
                // The clip around this already has the corners.
                draw_artwork(canvas, &self.icons, image.as_ref(), bounds, self.theme.px(*icon_size), &self.theme.palette);
            }
            Kind::Slider(Slider { value, material: Some(steps), .. }) => {
                let held = self.drag.as_ref().is_some_and(|drag| drag.id == element.id && drag.moving);
                draw_material_slider(canvas, bounds, *value, *steps, held, element.view.enabled, self.theme.scale, &self.theme.colors);
            }
            Kind::Slider(slider) => {
                let thumb = self.states.get(&element.id).and_then(|s| s.thumb.as_ref()).map_or(THUMB, |thumb| thumb.value());
                draw_slider(canvas, bounds, slider.value, thumb, self.theme.scale, &self.theme.colors);
            }
            Kind::Bars { values, most, rest } => draw_bars(canvas, bounds, values, *most, *rest, self.theme.scale),
            Kind::Squares { size, dark } => draw_squares(canvas, bounds, *size, dark),
            Kind::Switch { on } => {
                let thumb = self.states.get(&element.id).and_then(|s| s.switch.as_ref()).map_or(switch_thumb(*on), |[at, size]| (at.value(), size.value()));
                draw_switch(canvas, bounds, *on, thumb, self.theme.scale, &self.theme.colors);
            }
            Kind::Input(input) => {
                canvas.save();
                canvas.clip_rect(bounds, None, true);
                self.draw_input(canvas, element.id, input, bounds);
                canvas.restore();
            }
            Kind::Spinner { color } => {
                let since = self.states.get(&element.id).and_then(|s| s.since).unwrap_or(self.now);
                draw_spinner(canvas, bounds, ((self.now - since) / NANOS_PER_MS) as f32, *color, self.theme.scale);
            }
            Kind::Loading { color, track } => {
                let since = self.states.get(&element.id).and_then(|s| s.since).unwrap_or(self.now);
                draw_loading(canvas, bounds, ((self.now - since) / NANOS_PER_MS) as f32, *color, *track);
            }
            Kind::Widget(widget) => {
                canvas.save();
                canvas.clip_rect(bounds, None, true);
                widget.borrow().draw(canvas);
                canvas.restore();
            }
            Kind::Strip { .. } => {
                canvas.save();
                let side = self.theme.px(SIDE_ROOM);
                canvas.clip_rect(bounds.with_outset((0.0, side)), None, true);
                let within = self.inside(element, place);
                canvas.translate((-self.strip(element.id).map_or(0.0, |strip| strip.offset), 0.0));
                for child in &element.children {
                    // What is out of sight costs nothing.
                    let left = child.rect.left - self.strip(element.id).map_or(0.0, |strip| strip.offset);
                    if left < bounds.width() && left + child.rect.width() > 0.0 {
                        self.draw_element(canvas, child, within, scene);
                    }
                }
                canvas.restore();
                self.draw_bar(canvas, element);
                return;
            }
            Kind::Lazy(_) => {
                canvas.save();
                let side = self.theme.px(SIDE_ROOM);
                canvas.clip_rect(bounds.with_outset((side, 0.0)), None, true);
                for ghost in self.ghosts.iter().filter(|ghost| ghost.within == element.id) {
                    self.draw_element(canvas, &ghost.element, place, scene);
                }
                // A row that is carried goes over the others.
                let carried = self.carry.as_ref().map(|carry| carry.row_id);
                for row in self.children(element).filter(|row| Some(row.id) != carried).chain(self.children(element).filter(|row| Some(row.id) == carried)) {
                    self.draw_element(canvas, row, place, scene);
                }
                canvas.restore();
                self.draw_bar(canvas, element);
                return;
            }
        }
        let leaving = |i: usize| self.ghosts.iter().filter(move |ghost| ghost.within == element.id && ghost.at == i);
        for (i, child) in element.children.iter().enumerate() {
            leaving(i).for_each(|ghost| self.draw_element(canvas, &ghost.element, place, scene));
            self.draw_element(canvas, child, place, scene);
        }
        let after = self.ghosts.iter().filter(|ghost| ghost.within == element.id && ghost.at >= element.children.len());
        after.for_each(|ghost| self.draw_element(canvas, &ghost.element, place, scene));
    }

    fn draw_elevation(&self, canvas: &Canvas, shape: RRect, Elevation { dp, color }: Elevation) {
        let px = |dp: f32| dp * self.theme.scale;
        let color = |alpha: f32| color.with_alpha(alpha).skia();
        // The lamp hangs over the middle of the window's upper edge, and the higher the larger the window is.
        let up = px(500.0) * ((self.size.0.min(self.size.1) / px(450.0) + 2.0) / 3.0);
        let (height, lamp) = (Point3::new(0.0, 0.0, px(dp)), Point3::new(self.size.0 / 2.0, 0.0, up));
        shadow_utils::draw_shadow(canvas, &Path::rrect(shape, None), height, lamp, px(800.0), color(0.039), color(0.19), None);
    }

    fn draw_shadow(&self, canvas: &Canvas, shape: RRect, Shadow { radius, down, color }: Shadow) {
        let mut paint = Paint::default();
        paint.set_anti_alias(true).set_color(color.skia());
        paint.set_mask_filter(MaskFilter::blur(BlurStyle::Normal, sigma(radius * self.theme.scale), None));
        canvas.draw_rrect(shape.with_offset((0.0, down * self.theme.scale)), &paint);
    }
}

/// Material's indeterminate `CircularProgressIndicator` `ms` after it appeared: how far it is turned, and how long
/// the arc is, in degrees.
fn spinner_at(ms: f32) -> (f32, f32) {
    let ms = ms % 6_000.0;
    let steady = 1_080.0 * ms / 6_000.0;
    // A quarter turn in 300 ms, then a rest until 1.5 s are over.
    let quarters = (ms / 1_500.0).floor() + (ms % 1_500.0 / 300.0).min(1.0);
    let progress = if ms < 3_000.0 { 0.1 + 0.77 * ms / 3_000.0 } else { 0.87 - 0.77 * Easing::Cubic(0.2, 0.0, 0.0, 1.0).at((ms - 3_000.0) / 3_000.0) };
    (steady + 90.0 * quarters, progress * 360.0)
}

/// Where the heads and tails of the two lines are, from 0 to 1.
fn loading_at(ms: f32) -> [f32; 4] {
    let ms = ms % 1_750.0;
    [(0.0, 1_000.0), (250.0, 1_000.0), (650.0, 850.0), (900.0, 850.0)].map(|(delay, length)| Easing::Cubic(0.3, 0.0, 0.8, 0.15).at(((ms - delay) / length).clamp(0.0, 1.0)))
}

/// Two lines that run to the right, each a gap away from the track.
fn draw_loading(canvas: &Canvas, bounds: Rect, ms: f32, color: Rgba, track: Rgba) {
    let [first_head, first_tail, second_head, second_tail] = loading_at(ms);
    let stroke = bounds.height();
    let gap = stroke * 2.0 / bounds.width();
    let line = |from: f32, to: f32, color: Rgba| {
        if from == to {
            return;
        }
        let mut paint = Paint::default();
        paint.set_anti_alias(true).set_color(color.skia()).set_stroke_width(stroke).set_stroke_cap(paint::Cap::Round);
        let at = |share: f32| (bounds.left + (share * bounds.width()).clamp(stroke / 2.0, bounds.width() - stroke / 2.0), bounds.center_y());
        canvas.draw_line(at(from), at(to), &paint);
    };
    if first_head < 1.0 - gap {
        line(if first_head > 0.0 { first_head + gap } else { 0.0 }, 1.0, track);
    }
    if first_head > first_tail {
        line(first_head, first_tail, color);
    }
    if first_tail > gap {
        line(if second_head > 0.0 { second_head + gap } else { 0.0 }, if first_tail < 1.0 { first_tail - gap } else { 1.0 }, track);
    }
    if second_head > second_tail {
        line(second_head, second_tail, color);
    }
    if second_tail > gap {
        line(0.0, if second_tail < 1.0 { second_tail - gap } else { 1.0 }, track);
    }
}

fn draw_spinner(canvas: &Canvas, bounds: Rect, ms: f32, color: Rgba, scale: f32) {
    let (turned, sweep) = spinner_at(ms);
    let stroke = 4.0 * scale;
    let mut paint = Paint::default();
    paint.set_anti_alias(true).set_color(color.skia()).set_style(paint::Style::Stroke);
    paint.set_stroke_width(stroke).set_stroke_cap(paint::Cap::Round);
    canvas.save();
    canvas.rotate(turned, Some(bounds.center()));
    canvas.draw_arc(bounds.with_inset((stroke / 2.0, stroke / 2.0)), 0.0, sweep, false, &paint);
    canvas.restore();
}

#[cfg(test)]
mod tests {
    use super::{loading_at, spinner_at};

    #[test]
    fn the_spinner_turns_as_materials_keyframes_say() {
        for (ms, turned, sweep) in [(0.0, 0.0, 36.0), (300.0, 144.0, 63.72), (1_500.0, 360.0, 174.6), (1_650.0, 432.0, 188.46), (3_000.0, 720.0, 313.2), (6_000.0, 0.0, 36.0)] {
            let (a, b) = spinner_at(ms);
            assert!((a - turned).abs() < 0.01 && (b - sweep).abs() < 0.01, "{ms}: {a} {b}");
        }
    }

    #[test]
    fn the_lines_run_through_once_in_each_cycle() {
        assert_eq!(loading_at(0.0), [0.0; 4]);
        assert_eq!(loading_at(250.0)[1], 0.0);
        let [first_head, first_tail, second_head, second_tail] = loading_at(1_000.0);
        assert!(first_head == 1.0 && first_tail > 0.4 && second_head > second_tail && second_tail > 0.0, "{first_tail} {second_head} {second_tail}");
        assert_eq!(loading_at(1_749.9)[..3], [1.0; 3]);
        assert_eq!(loading_at(1_750.0), loading_at(0.0));
    }
}
