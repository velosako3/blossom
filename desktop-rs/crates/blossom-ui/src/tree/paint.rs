// SPDX-License-Identifier: AGPL-3.0-or-later
//! Drawing the elements, with the calls Compose makes for the same modifiers.

use skia_safe::{BlurStyle, Canvas, M44, MaskFilter, Paint, RRect, Rect};

use super::{Element, FindImage, Place, THUMB, Tree};
use crate::glass::sigma;
use crate::painter::{draw_artwork, draw_slider};
use crate::view::{Kind, Shadow};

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
        background(canvas);
        let Some(root) = &self.root else { return };
        let page = self.page(root, Place::default());
        self.draw_element(canvas, root, Place::default(), &Scene { background, image, page });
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

    fn draw_element(&self, canvas: &Canvas, element: &Element<M>, parent: Place, scene: &Scene<M>) {
        let look = &element.view.look;
        let place = self.place(element, parent);
        let (w, h) = (element.rect.width(), element.rect.height());
        let bounds = Rect::from_wh(w, h);
        canvas.save();
        canvas.translate((element.rect.left, element.rect.top));
        let scale = self.press_scale(element.id);
        if scale != 1.0 {
            // One matrix, put together like Compose's: with a different order of additions, letters land a fraction of a
            // pixel off.
            let mut squeeze = M44::translate(w / 2.0, h / 2.0, 0.0);
            squeeze.pre_scale(scale, scale);
            squeeze.pre_translate(-w / 2.0, -h / 2.0, 0.0);
            canvas.concat_44(&squeeze);
        }
        if look.alpha < 1.0 {
            canvas.clip_rect(bounds, None, true);
            canvas.save_layer_alpha_f(bounds, look.alpha);
        }
        let radius = (look.radius.unwrap_or(0.0) * self.theme.scale).min(w.min(h) / 2.0);
        let shape = RRect::new_rect_xy(bounds, radius, radius);
        if let Some(shadow) = look.shadow {
            self.draw_shadow(canvas, shape, shadow);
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
        if look.alpha < 1.0 {
            canvas.restore();
        }
        canvas.restore();
    }

    fn draw_content(&self, canvas: &Canvas, element: &Element<M>, place: Place, scene: &Scene<M>) {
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
                    label.draw(canvas, 0.0, 0.0);
                }
            }
            Kind::Icon { icon, size, tint } => self.icons.draw(canvas, icon, 0.0, 0.0, size * self.theme.scale, *tint),
            Kind::Artwork { url, icon_size } => {
                let image = url.as_ref().and_then(|url| (scene.image)(url, bounds.width().max(bounds.height()) as i32));
                // The clip around this already has the corners.
                draw_artwork(canvas, &self.icons, image.as_ref(), bounds, self.theme.px(*icon_size), &self.theme.palette);
            }
            Kind::Slider(slider) => {
                let thumb = self.states.get(&element.id).and_then(|s| s.thumb.as_ref()).map_or(THUMB, |thumb| thumb.value());
                draw_slider(canvas, bounds, slider.value, thumb, self.theme.scale, &self.theme.colors);
            }
            Kind::Lazy(_) => {
                canvas.save();
                let side = self.theme.px(SIDE_ROOM);
                canvas.clip_rect(bounds.with_outset((side, 0.0)), None, true);
                for row in self.children(element) {
                    self.draw_element(canvas, row, place, scene);
                }
                canvas.restore();
                return;
            }
        }
        for child in &element.children {
            self.draw_element(canvas, child, place, scene);
        }
    }

    fn draw_shadow(&self, canvas: &Canvas, shape: RRect, Shadow { radius, down, color }: Shadow) {
        let mut paint = Paint::default();
        paint.set_anti_alias(true).set_color(color.skia());
        paint.set_mask_filter(MaskFilter::blur(BlurStyle::Normal, sigma(radius * self.theme.scale), None));
        canvas.draw_rrect(shape.with_offset((0.0, down * self.theme.scale)), &paint);
    }
}
