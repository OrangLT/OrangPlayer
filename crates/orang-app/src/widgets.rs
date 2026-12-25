use crate::{
    assets::Assets,
    theme::{self, TEXT, TEXT_LG, TEXT_SM, TEXT_XL, TEXT_XS, Theme},
};
use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Frame, Key, Layout, Margin,
    Mesh, Painter, Pos2, Rect, Response, RichText, ScrollArea, Sense, Shape, Stroke, StrokeKind,
    TextEdit, TextureId, Ui, Vec2, WidgetInfo, accesskit::Role,
    epaint::{
        RectShape, Vertex, WHITE_UV,
        text::{LayoutJob, TextFormat},
    },
    pos2, vec2,
};
use std::{
    f32::consts::{FRAC_PI_2, TAU},
    ops::RangeInclusive,
    sync::Arc,
};

const FULL_UV: Rect = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));

#[inline]
fn cr_from_f32(r: f32) -> CornerRadius {
    CornerRadius::same(r.round().clamp(0.0, 255.0) as u8)
}

#[inline]
fn mul_alpha(c: Color32, factor: f32) -> Color32 {
    if factor >= 0.999 {
        c
    } else {
        c.gamma_multiply(factor.clamp(0.0, 1.0))
    }
}

/// unlike scope_builder the layout cursor stays where it was
pub fn pinned<R>(ui: &mut Ui, builder: egui::UiBuilder, f: impl FnOnce(&mut Ui) -> R) -> R {
    let mut child = ui.new_child(builder);
    let out = f(&mut child);
    ui.expand_to_include_rect(child.min_rect());
    out
}

fn layout_tracked_singleline(
    painter: &Painter,
    text: &str,
    font_id: FontId,
    color: Color32,
    letter_spacing: f32,
) -> Arc<egui::Galley> {
    let mut job = LayoutJob::default();
    job.break_on_newline = false;
    job.append(
        text,
        0.0,
        TextFormat {
            font_id,
            color,
            extra_letter_spacing: letter_spacing,
            ..Default::default()
        },
    );
    painter.layout_job(job)
}

pub fn draw_icon(ui: &Ui, assets: &mut Assets, rect: Rect, name: &str, color: Color32) {
    draw_icon_painter(ui.painter(), ui.ctx(), assets, rect, name, color);
}

pub fn draw_icon_painter(
    painter: &Painter,
    ctx: &egui::Context,
    assets: &mut Assets,
    rect: Rect,
    name: &str,
    color: Color32,
) {
    if name.is_empty() || !rect.is_positive() {
        return;
    }
    let logical = rect.width().max(rect.height());
    if let Some(tex_id) = assets.icons.get(ctx, name, logical) {
        painter.image(tex_id, rect, FULL_UV, color);
    }
}

pub fn draw_rotating_icon(ui: &Ui, assets: &mut Assets, rect: Rect, name: &str, color: Color32) {
    draw_rotating_icon_period(ui, assets, rect, name, color, 0.9);
}

pub fn draw_rotating_icon_period(
    ui: &Ui,
    assets: &mut Assets,
    rect: Rect,
    name: &str,
    color: Color32,
    period_secs: f32,
) {
    if name.is_empty() || !rect.is_positive() {
        return;
    }
    let logical = rect.width().max(rect.height());
    if let Some(tex_id) = assets.icons.get(ui.ctx(), name, logical) {
        let t = ui.input(|i| i.time) as f32;
        let angle = (t / period_secs.max(0.05)).fract() * TAU;
        // RectShape turns the square but not the picture in it
        let mut mesh = Mesh::with_texture(tex_id);
        mesh.add_rect_with_uv(rect, FULL_UV, color);
        mesh.rotate(egui::emath::Rot2::from_angle(angle), rect.center());
        ui.painter().add(Shape::mesh(mesh));
        ui.ctx().request_repaint();
    }
}

pub fn draw_logo(ui: &Ui, assets: &mut Assets, rect: Rect) {
    if !rect.is_positive() {
        return;
    }
    let logical = rect.width().max(rect.height());
    if let Some(tex_id) = assets.icons.logo(ui.ctx(), logical) {
        ui.painter().image(tex_id, rect, FULL_UV, Color32::WHITE);
    }
}

pub fn brand_button(
    ui: &mut Ui,
    assets: &mut Assets,
    theme: &Theme,
    text: &str,
    glyph: Option<&str>,
    secondary: bool,
    enabled: bool,
) -> Response {
    let has_glyph = glyph.is_some_and(|g| !g.is_empty());
    let base_fg = if secondary {
        theme.ink
    } else {
        theme.ink_on_primary
    };
    let alpha_mul = if enabled { 1.0 } else { 0.5 };
    let fg = mul_alpha(base_fg, alpha_mul);

    let galley = ui.painter().layout_no_wrap(text.to_owned(), theme::font_bold(TEXT), fg);
    let content_w = galley.size().x + if has_glyph { 16.0 + 8.0 } else { 0.0 };
    let desired = vec2(content_w + 36.0, 40.0);

    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, mut resp) = ui.allocate_exact_size(desired, sense);
    if enabled && resp.hovered() {
        resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    }

    follow_focus(&resp);
    if ui.is_rect_visible(rect) {
        let hovered = enabled && resp.hovered();
        let pressed = enabled && resp.is_pointer_button_down_on();
        let focused = enabled && resp.has_focus();

        let hover_t = ui
            .ctx()
            .animate_bool_with_time(resp.id.with("hov"), hovered, theme.fast_secs());
        let press_t = ui
            .ctx()
            .animate_bool_with_time(resp.id.with("prs"), pressed, theme.fast_secs());

        let bg = if secondary {
            theme::lerp_color(theme.surface3, theme.surface4, hover_t)
        } else {
            let base = theme::lerp_color(theme.primary, theme.primary_hover, hover_t);
            theme::lerp_color(base, theme.primary_active, press_t)
        };
        let bg = mul_alpha(bg, alpha_mul);

        let stroke = if focused {
            Stroke::new(2.0, mul_alpha(theme.ink, alpha_mul))
        } else if secondary {
            Stroke::new(1.0, mul_alpha(theme.border_strong, alpha_mul))
        } else {
            Stroke::NONE
        };

        ui.painter()
            .rect(rect, cr_from_f32(theme.radius), bg, stroke, StrokeKind::Inside);

        let start_x = rect.center().x - content_w * 0.5;
        let cy = rect.center().y;
        let mut cursor_x = start_x;
        if let Some(g) = glyph.filter(|g| !g.is_empty()) {
            let icon_rect = Rect::from_center_size(pos2(cursor_x + 8.0, cy), vec2(16.0, 16.0));
            draw_icon(ui, assets, icon_rect, g, fg);
            cursor_x += 16.0 + 8.0;
        }
        let text_pos = pos2(cursor_x, cy - galley.size().y * 0.5);
        ui.painter().galley(text_pos, galley, fg);
    }

    resp.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, text));
    resp
}

pub fn focus_ring(ui: &egui::Ui, theme: &Theme, resp: &Response, radius: egui::CornerRadius) {
    if resp.has_focus() {
        ui.painter().rect_stroke(resp.rect, radius, Stroke::new(2.0, theme.primary), StrokeKind::Inside);
    }
    follow_focus(resp);
}

pub fn follow_focus(resp: &Response) {
    if resp.gained_focus() {
        // a slide would still run when the next key comes
        resp.scroll_to_me_animation(None, egui::style::ScrollAnimation::none());
        resp.ctx.request_repaint();
    }
}

#[allow(clippy::too_many_arguments)]
pub fn icon_button(
    ui: &mut Ui,
    assets: &mut Assets,
    theme: &Theme,
    glyph: &str,
    size: f32,
    color: Option<Color32>,
    active: bool,
    tip: &str,
    enabled: bool,
) -> Response {
    let side = size + 16.0;
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, mut resp) = ui.allocate_exact_size(vec2(side, side), sense);
    if enabled && resp.hovered() {
        resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    }
    if !tip.is_empty() {
        resp = resp.on_hover_text(tip);
    }

    follow_focus(&resp);
    if ui.is_rect_visible(rect) {
        let hovered = enabled && resp.hovered();
        let pressed = enabled && resp.is_pointer_button_down_on();
        let focused = enabled && resp.has_focus();
        let alpha_mul = if enabled { 1.0 } else { 0.4 };

        let hov_t = ui
            .ctx()
            .animate_bool_with_time(resp.id.with("hov"), hovered, theme.fast_secs());
        let prs_t = ui
            .ctx()
            .animate_bool_with_time(resp.id.with("prs"), pressed, theme.fast_secs());

        let bg_rest = Color32::TRANSPARENT;
        let bg = theme::lerp_color(bg_rest, theme.surface3, hov_t);
        let bg = theme::lerp_color(bg, theme.surface4, prs_t);
        let bg = mul_alpha(bg, alpha_mul);

        let stroke = if focused {
            Stroke::new(2.0, mul_alpha(theme.primary, alpha_mul))
        } else {
            Stroke::NONE
        };

        if bg != Color32::TRANSPARENT || stroke != Stroke::NONE {
            ui.painter()
                .rect(rect, cr_from_f32(theme.radius), bg, stroke, StrokeKind::Inside);
        }

        let icon_color = if active {
            theme.primary
        } else if hovered {
            theme.ink
        } else {
            color.unwrap_or(theme.ink_secondary)
        };
        let icon_rect = Rect::from_center_size(rect.center(), vec2(size, size));
        draw_icon(ui, assets, icon_rect, glyph, mul_alpha(icon_color, alpha_mul));
    }

    resp.widget_info(|| WidgetInfo::selected(Role::Button, enabled, active, if tip.is_empty() { glyph } else { tip }));
    resp
}

pub fn play_button(
    ui: &mut Ui,
    assets: &mut Assets,
    theme: &Theme,
    diameter: f32,
    playing: bool,
    busy: bool,
    enabled: bool,
) -> Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, mut resp) = ui.allocate_exact_size(vec2(diameter, diameter), sense);
    if enabled && resp.hovered() {
        resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    }

    follow_focus(&resp);
    if ui.is_rect_visible(rect) {
        let hovered = enabled && resp.hovered();
        let pressed = enabled && resp.is_pointer_button_down_on();
        let focused = enabled && resp.has_focus();
        let alpha_mul = if enabled { 1.0 } else { 0.5 };

        let target_scale = if pressed {
            0.95
        } else if hovered {
            1.06
        } else {
            1.0
        };
        let scale = ui.ctx().animate_value_with_time(
            resp.id.with("scale"),
            target_scale,
            theme.fast_secs(),
        );

        let bg = if pressed {
            theme.primary_active
        } else if hovered {
            theme.primary_hover
        } else {
            theme.primary
        };
        let bg = mul_alpha(bg, alpha_mul);
        let stroke = if focused {
            Stroke::new(2.0, mul_alpha(theme.ink, alpha_mul))
        } else {
            Stroke::NONE
        };

        let radius = (diameter * 0.5) * scale;
        ui.painter().circle(rect.center(), radius, bg, stroke);

        let icon_size = (diameter * 0.45).round();
        let fg = mul_alpha(theme.ink_on_primary, alpha_mul);
        if busy {
            let icon_rect = Rect::from_center_size(rect.center(), vec2(icon_size, icon_size));
            draw_rotating_icon(ui, assets, icon_rect, "loader-circle", fg);
        } else {
            let offset_x = if playing { 0.0 } else { 1.0 };
            let icon_rect = Rect::from_center_size(
                pos2(rect.center().x + offset_x, rect.center().y),
                vec2(icon_size, icon_size),
            );
            let glyph = if playing { "pause-fill" } else { "play-fill" };
            draw_icon(ui, assets, icon_rect, glyph, fg);
        }
    }

    let name = if busy { "Loading" } else if playing { "Pause" } else { "Play" };
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, name));
    resp
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SliderResponse {
    pub changed: bool,
    pub released: bool,
    pub dragging: bool,
}

#[allow(clippy::too_many_arguments)]
pub fn seek_slider(
    ui: &mut Ui,
    theme: &Theme,
    value: &mut f64,
    range: RangeInclusive<f64>,
    fill: Option<Color32>,
    enabled: bool,
    vertical: bool,
    step: Option<f64>,
    label: &str,
) -> SliderResponse {
    let length = if vertical {
        120.0
    } else {
        ui.available_width().max(16.0)
    };
    seek_slider_with_length(ui, theme, value, range, fill, enabled, vertical, step, length, label)
}

#[allow(clippy::too_many_arguments)]
pub fn seek_slider_with_length(
    ui: &mut Ui,
    theme: &Theme,
    value: &mut f64,
    range: RangeInclusive<f64>,
    fill: Option<Color32>,
    enabled: bool,
    vertical: bool,
    step: Option<f64>,
    length: f32,
    label: &str,
) -> SliderResponse {
    let min = *range.start();
    let max = *range.end();
    let span = (max - min).max(1e-12);

    let desired = if vertical {
        vec2(20.0, length.max(20.0))
    } else {
        vec2(length.max(16.0), 20.0)
    };
    let sense = if enabled {
        Sense::click_and_drag()
    } else {
        Sense::hover()
    };
    let (rect, mut resp) = ui.allocate_exact_size(desired, sense);
    if enabled && (resp.hovered() || resp.dragged()) {
        resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    }

    let mut out = SliderResponse::default();
    let prev = *value;
    let quantize = |v: f64| -> f64 {
        let clamped = v.clamp(min, max);
        if let Some(s) = step.filter(|&s| s > 0.0) {
            (min + ((clamped - min) / s).round() * s).clamp(min, max)
        } else {
            clamped
        }
    };

    if enabled {
        let handle_r = 8.0f32;
        if resp.is_pointer_button_down_on() || resp.dragged() || resp.clicked() {
            if let Some(pos) = resp.interact_pointer_pos() {
                let norm = if vertical {
                    let travel = (rect.height() - handle_r * 2.0).max(1.0);
                    ((rect.bottom() - handle_r - pos.y) / travel).clamp(0.0, 1.0)
                } else {
                    let travel = (rect.width() - handle_r * 2.0).max(1.0);
                    ((pos.x - (rect.left() + handle_r)) / travel).clamp(0.0, 1.0)
                };
                *value = quantize(min + norm as f64 * span);
            }
        }

        if resp.has_focus() {
            let delta_step = step.unwrap_or(span * 0.05);
            let mut key_delta = 0.0;
            ui.input(|i| {
                if i.key_pressed(Key::ArrowRight) || i.key_pressed(Key::ArrowUp) {
                    key_delta += delta_step;
                }
                if i.key_pressed(Key::ArrowLeft) || i.key_pressed(Key::ArrowDown) {
                    key_delta -= delta_step;
                }
            });
            if key_delta != 0.0 {
                *value = quantize(*value + key_delta);
                out.released = true;
            }
        }

        out.dragging = resp.dragged() || resp.is_pointer_button_down_on();
        out.changed = (*value - prev).abs() > 1e-9;
        if resp.drag_stopped() || (resp.clicked() && !resp.dragged()) {
            out.released = true;
        }
    }

    let now = *value;
    resp.widget_info(|| WidgetInfo::slider(enabled, now, label));

    follow_focus(&resp);
    if ui.is_rect_visible(rect) {
        let t = ((*value - min) / span).clamp(0.0, 1.0) as f32;
        // solid colors, a see through knob would show the line under it
        let fill_color = if enabled { fill.unwrap_or(theme.primary) } else { theme.border_strong };
        let track_color = theme.surface4;

        let active = enabled && (resp.hovered() || out.dragging || resp.has_focus());
        let handle_scale = ui.ctx().animate_value_with_time(
            resp.id.with("hscale"),
            if active { 1.0 } else { 0.75 },
            theme.fast_secs(),
        );
        let handle_r = 8.0;

        let (track_rect, fill_rect, handle_center) = if vertical {
            let cx = rect.center().x;
            let tr = Rect::from_min_max(pos2(cx - 3.0, rect.top()), pos2(cx + 3.0, rect.bottom()));
            let travel = (rect.height() - handle_r * 2.0).max(0.0);
            let hy = rect.bottom() - handle_r - t * travel;
            let fr = Rect::from_min_max(pos2(cx - 3.0, hy), pos2(cx + 3.0, rect.bottom()));
            (tr, fr, pos2(cx, hy))
        } else {
            let cy = rect.center().y;
            let tr = Rect::from_min_max(pos2(rect.left(), cy - 3.0), pos2(rect.right(), cy + 3.0));
            let travel = (rect.width() - handle_r * 2.0).max(0.0);
            let hx = rect.left() + handle_r + t * travel;
            let fr = Rect::from_min_max(pos2(rect.left(), cy - 3.0), pos2(hx, cy + 3.0));
            (tr, fr, pos2(hx, cy))
        };

        let track_cr = CornerRadius::same(3);
        ui.painter().rect_filled(track_rect, track_cr, track_color);
        if fill_rect.is_positive() {
            ui.painter().rect_filled(fill_rect, track_cr, fill_color);
        }

        let handle_stroke = if enabled && resp.has_focus() {
            Stroke::new(2.0, theme.ink)
        } else {
            Stroke::NONE
        };
        ui.painter()
            .circle(handle_center, handle_r * handle_scale, fill_color, handle_stroke);
    }

    out
}

/// true when toggled
pub fn toggle_row(
    ui: &mut Ui,
    theme: &Theme,
    text: &str,
    hint: &str,
    checked: &mut bool,
    enabled: bool,
) -> bool {
    let alpha_mul = if enabled { 1.0 } else { 0.5 };
    let avail_w = ui.available_width().max(100.0);
    let switch_w = 44.0;
    let gap = 12.0;
    let text_w = (avail_w - switch_w - gap).max(40.0);

    let title_color = mul_alpha(theme.ink, alpha_mul);
    let hint_color = mul_alpha(theme.ink_muted, alpha_mul);

    let title_galley = ui
        .painter()
        .layout(text.to_owned(), theme::font_regular(TEXT), title_color, text_w);
    let hint_galley = if hint.is_empty() {
        None
    } else {
        Some(ui.painter().layout(
            hint.to_owned(),
            theme::font_regular(TEXT_SM),
            hint_color,
            text_w,
        ))
    };

    let text_h = title_galley.size().y
        + hint_galley
            .as_ref()
            .map_or(0.0, |g| 2.0 + g.size().y);
    let row_h = text_h.max(32.0);

    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, mut resp) = ui.allocate_exact_size(vec2(avail_w, row_h), sense);
    if enabled && resp.hovered() {
        resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    }

    let mut toggled = false;
    if enabled && resp.clicked() {
        *checked = !*checked;
        toggled = true;
    }

    let on = *checked;
    resp.widget_info(|| WidgetInfo::selected(Role::Switch, enabled, on, if hint.is_empty() { text.to_owned() } else { format!("{text}. {hint}") }));

    follow_focus(&resp);
    if ui.is_rect_visible(rect) {
        let text_top = rect.center().y - text_h * 0.5;
        ui.painter()
            .galley(pos2(rect.left(), text_top), title_galley.clone(), title_color);
        if let Some(hg) = hint_galley {
            ui.painter().galley(
                pos2(rect.left(), text_top + title_galley.size().y + 2.0),
                hg,
                hint_color,
            );
        }

        let anim = ui
            .ctx()
            .animate_bool_with_time(resp.id.with("chk"), *checked, theme.fast_secs());

        let pill_x = rect.right() - switch_w + 2.0;
        let pill_y = rect.center().y - 11.0;
        let pill_rect = Rect::from_min_size(pos2(pill_x, pill_y), vec2(40.0, 22.0));
        let pill_r = if theme.radius > 0.0 { 11.0 } else { 0.0 };
        let pill_bg = mul_alpha(
            theme::lerp_color(theme.surface4, theme.primary, anim),
            alpha_mul,
        );
        let pill_stroke = if enabled && resp.has_focus() {
            Stroke::new(2.0, mul_alpha(theme.ink, alpha_mul))
        } else {
            Stroke::NONE
        };
        ui.painter().rect(
            pill_rect,
            cr_from_f32(pill_r),
            pill_bg,
            pill_stroke,
            StrokeKind::Inside,
        );

        let thumb_x = pill_rect.left() + 3.0 + anim * (40.0 - 16.0 - 6.0);
        let thumb_rect = Rect::from_min_size(pos2(thumb_x, pill_rect.top() + 3.0), vec2(16.0, 16.0));
        let thumb_r = if theme.radius > 0.0 { 8.0 } else { 0.0 };
        let thumb_color = mul_alpha(
            theme::lerp_color(theme.ink_secondary, theme.ink_on_primary, anim),
            alpha_mul,
        );
        ui.painter()
            .rect_filled(thumb_rect, cr_from_f32(thumb_r), thumb_color);
    }

    toggled
}

pub fn segmented(
    ui: &mut Ui,
    theme: &Theme,
    options: &[&str],
    current: &str,
) -> Option<String> {
    if options.is_empty() {
        return None;
    }

    let mut pill_specs = Vec::with_capacity(options.len());
    let mut row_w = 0.0f32;
    for (idx, &opt) in options.iter().enumerate() {
        let selected = opt == current;
        let fg = if selected {
            theme.ink_on_primary
        } else {
            theme.ink_secondary
        };
        let galley = ui.painter().layout_no_wrap(opt.to_owned(), theme::font_bold(TEXT), fg);
        let w = (galley.size().x + 24.0).max(56.0);
        if idx > 0 {
            row_w += 2.0;
        }
        row_w += w;
        pill_specs.push((opt, selected, fg, galley, w));
    }

    let total_w = row_w + 8.0;
    let (outer_rect, outer_resp) = ui.allocate_exact_size(vec2(total_w, 34.0), Sense::hover());

    if ui.is_rect_visible(outer_rect) {
        ui.painter().rect(
            outer_rect,
            cr_from_f32(theme.radius),
            theme.surface3,
            Stroke::new(1.0, theme.border),
            StrokeKind::Inside,
        );
    }

    let pill_r = if theme.radius > 0.0 {
        (theme.radius - 2.0).max(0.0)
    } else {
        0.0
    };
    let mut picked = None;
    let mut x = outer_rect.left() + 4.0;
    let y = outer_rect.top() + 4.0;
    let base_id = outer_resp.id.with("seg");

    for (idx, (opt, selected, fg, galley, w)) in pill_specs.into_iter().enumerate() {
        let pill_rect = Rect::from_min_size(pos2(x, y), vec2(w, 26.0));
        let resp = ui.interact(pill_rect, base_id.with(idx), Sense::click());
        if resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        if resp.clicked() {
            picked = Some(opt.to_owned());
        }
        resp.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, selected, opt));

        follow_focus(&resp);
        if ui.is_rect_visible(pill_rect) {
            let hov_t = ui
                .ctx()
                .animate_bool_with_time(resp.id.with("hov"), resp.hovered(), theme.fast_secs());
            let sel_t = ui
                .ctx()
                .animate_bool_with_time(resp.id.with("sel"), selected, theme.fast_secs());

            let hover_bg = theme::lerp_color(Color32::TRANSPARENT, theme.surface4, hov_t);
            let bg = theme::lerp_color(hover_bg, theme.primary, sel_t);
            let stroke = if resp.has_focus() {
                Stroke::new(2.0, theme.ink)
            } else {
                Stroke::NONE
            };
            if bg != Color32::TRANSPARENT || stroke != Stroke::NONE {
                ui.painter()
                    .rect(pill_rect, cr_from_f32(pill_r), bg, stroke, StrokeKind::Inside);
            }
            let text_pos = pos2(
                pill_rect.center().x - galley.size().x * 0.5,
                pill_rect.center().y - galley.size().y * 0.5,
            );
            ui.painter().galley(text_pos, galley, fg);
        }

        x += w + 2.0;
    }

    picked
}

#[derive(Debug, Clone)]
pub struct TabItem<'a> {
    pub id: &'a str,
    pub label: &'a str,
    pub count: Option<usize>,
    pub busy: bool,
}

impl<'a> TabItem<'a> {
    pub const fn new(id: &'a str, label: &'a str) -> Self {
        Self {
            id,
            label,
            count: None,
            busy: false,
        }
    }

    pub const fn with_count(mut self, count: usize) -> Self {
        self.count = Some(count);
        self
    }

    pub const fn with_busy(mut self, busy: bool) -> Self {
        self.busy = busy;
        self
    }
}

pub fn tab_strip(
    ui: &mut Ui,
    assets: &mut Assets,
    theme: &Theme,
    tabs: &[TabItem<'_>],
    current: &str,
) -> Option<String> {
    let mut picked = None;

    let strip_salt = ui
        .scope_id()
        .with("tab_strip")
        .with(tabs.first().map(|t| t.id).unwrap_or(""));

    ScrollArea::horizontal()
        .id_salt(strip_salt)
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;

                for tab in tabs {
                    let selected = tab.id == current;
                    let font = if selected {
                        theme::font_semibold(TEXT)
                    } else {
                        theme::font_medium(TEXT)
                    };

                    let count_str = if !tab.busy {
                        tab.count.map(|c| c.to_string())
                    } else {
                        None
                    };

                    let measure_label =
                        ui.painter()
                            .layout_no_wrap(tab.label.to_owned(), font.clone(), theme.ink);
                    let count_galley = count_str.as_ref().map(|s| {
                        ui.painter().layout_no_wrap(
                            s.clone(),
                            theme::font_regular(TEXT_XS),
                            theme.ink_muted,
                        )
                    });

                    let extra_w = if tab.busy {
                        6.0 + 12.0
                    } else if let Some(ref cg) = count_galley {
                        6.0 + cg.size().x
                    } else {
                        0.0
                    };
                    let content_w = measure_label.size().x + extra_w;
                    let tab_w = content_w + 24.0;

                    let (rect, mut resp) = ui.allocate_exact_size(vec2(tab_w, 36.0), Sense::click());
                    if resp.hovered() {
                        resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                    }
                    if resp.clicked() {
                        picked = Some(tab.id.to_owned());
                    }
                    resp.widget_info(|| WidgetInfo::selected(Role::Tab, true, selected, tab.label));
                    follow_focus(&resp);

                    if ui.is_rect_visible(rect) {
                        if resp.has_focus() {
                            ui.painter().rect_stroke(
                                rect,
                                cr_from_f32(theme.radius),
                                Stroke::new(2.0, theme.primary),
                                StrokeKind::Inside,
                            );
                        }

                        let underline_t = ui.ctx().animate_bool_with_time_and_easing(
                            resp.id.with("tab_ul"),
                            selected,
                            theme.normal_secs(),
                            theme::ease_out_cubic,
                        );
                        let ul_w = ((tab_w - 16.0).max(0.0)) * underline_t;
                        if ul_w > 0.5 {
                            let ul_rect = Rect::from_min_max(
                                pos2(rect.center().x - ul_w * 0.5, rect.bottom() - 2.0),
                                pos2(rect.center().x + ul_w * 0.5, rect.bottom()),
                            );
                            ui.painter()
                                .rect_filled(ul_rect, CornerRadius::same(1), theme.primary);
                        }

                        let label_color = if selected {
                            theme.ink
                        } else if resp.hovered() {
                            theme.ink_secondary
                        } else {
                            theme.ink_muted
                        };
                        let label_galley =
                            ui.painter()
                                .layout_no_wrap(tab.label.to_owned(), font, label_color);

                        let start_x = rect.center().x - content_w * 0.5;
                        let cy = rect.center().y;
                        ui.painter().galley(
                            pos2(start_x, cy - label_galley.size().y * 0.5),
                            label_galley.clone(),
                            label_color,
                        );

                        let right_x = start_x + label_galley.size().x + 6.0;
                        if tab.busy {
                            let spin_rect =
                                Rect::from_center_size(pos2(right_x + 6.0, cy), vec2(12.0, 12.0));
                            draw_rotating_icon(
                                ui,
                                assets,
                                spin_rect,
                                "loader-circle",
                                theme.ink_muted,
                            );
                        } else if let Some(cg) = count_galley {
                            ui.painter().galley(
                                pos2(right_x, cy - cg.size().y * 0.5),
                                cg,
                                theme.ink_muted,
                            );
                        }
                    }
                }
            });
        });

    if picked.is_some() {
        ui.ctx().request_discard("tab changed");
    }
    picked
}

#[allow(clippy::too_many_arguments)]
pub fn search_field(
    ui: &mut Ui,
    assets: &mut Assets,
    theme: &Theme,
    text: &mut String,
    placeholder: &str,
    glyph: Option<&str>,
    height: f32,
    font_size: f32,
    request_focus: bool,
) -> Response {
    let has_glyph = glyph.is_some_and(|g| !g.is_empty());
    let avail_w = ui.available_width().max(80.0);
    let (rect, bg_resp) = ui.allocate_exact_size(vec2(avail_w, height), Sense::click());

    let edit_id = bg_resp.id.with("edit");
    let was_focused = ui.memory(|m| m.has_focus(edit_id));
    let focus_t = ui
        .ctx()
        .animate_bool_with_time(bg_resp.id.with("foc"), was_focused, theme.fast_secs());
    let border_color = theme::lerp_color(theme.border, theme.primary, focus_t);

    if ui.is_rect_visible(rect) {
        ui.painter().rect(
            rect,
            cr_from_f32(theme.radius),
            theme.surface3,
            Stroke::new(1.0, border_color),
            StrokeKind::Inside,
        );
        if let Some(g) = glyph.filter(|g| !g.is_empty()) {
            let icon_rect =
                Rect::from_center_size(pos2(rect.left() + 12.0 + 8.0, rect.center().y), vec2(16.0, 16.0));
            draw_icon(ui, assets, icon_rect, g, theme.ink_muted);
        }
    }

    let left_pad = if has_glyph { 38.0 } else { 12.0 };
    let right_pad = 12.0;
    let inner_rect = Rect::from_min_max(
        pos2(rect.left() + left_pad, rect.top() + 2.0),
        pos2((rect.right() - right_pad).max(rect.left() + left_pad + 8.0), rect.bottom() - 2.0),
    );

    let edit = TextEdit::singleline(text)
        .id(edit_id)
        .frame(Frame::NONE)
        .margin(Margin::ZERO)
        .background_color(Color32::TRANSPARENT)
        .font(theme::font_regular(font_size))
        .text_color(theme.ink)
        .hint_text(
            RichText::new(placeholder)
                .font(theme::font_regular(font_size))
                .color(theme.ink_muted),
        )
        .align(Align2::LEFT_CENTER)
        .desired_width(inner_rect.width());

    let resp = ui.put(inner_rect, edit);
    if request_focus || bg_resp.clicked() {
        resp.request_focus();
    }

    // the focus changed this frame, so draw the border again
    if resp.has_focus() != was_focused && ui.is_rect_visible(rect) {
        let immediate = if resp.has_focus() {
            theme.primary
        } else {
            theme.border
        };
        ui.painter().rect_stroke(
            rect,
            cr_from_f32(theme.radius),
            Stroke::new(1.0, immediate),
            StrokeKind::Inside,
        );
    }

    resp
}

/// true when the action is clicked
pub fn section_title(
    ui: &mut Ui,
    theme: &Theme,
    text: &str,
    action: Option<&str>,
) -> bool {
    let mut clicked = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.label(
            RichText::new(text)
                .font(theme::font_bold(TEXT_XL))
                .color(theme.ink),
        );
        if let Some(act) = action.filter(|a| !a.is_empty()) {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let galley = ui.painter().layout_no_wrap(
                    act.to_owned(),
                    theme::font_semibold(TEXT_SM),
                    theme.ink_muted,
                );
                let (rect, mut resp) = ui.allocate_exact_size(galley.size(), Sense::click());
                if resp.hovered() {
                    resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                }
                let color = if resp.hovered() {
                    theme.primary
                } else {
                    theme.ink_muted
                };
                if ui.is_rect_visible(rect) {
                    let g = ui.painter().layout_no_wrap(
                        act.to_owned(),
                        theme::font_semibold(TEXT_SM),
                        color,
                    );
                    ui.painter().galley(rect.min, g, color);
                }
                if resp.clicked() {
                    clicked = true;
                }
            });
        }
    });
    clicked
}

pub fn settings_card<R>(
    ui: &mut Ui,
    theme: &Theme,
    title: &str,
    subtitle: &str,
    link_url: Option<(&str, &str)>,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> R {
    let frame = Frame::NONE
        .fill(theme.surface1)
        .stroke(Stroke::new(1.0, theme.border))
        .corner_radius(theme.corner_radius_large())
        .inner_margin(Margin {
            left: 20,
            right: 20,
            top: 18,
            bottom: 16,
        });

    frame
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(
                    RichText::new(title)
                        .font(theme::font_bold(TEXT_LG))
                        .color(theme.ink),
                );
                if !subtitle.is_empty() || link_url.is_some() {
                    if let Some((label, url)) = link_url {
                        if let Some((before, after)) = subtitle.split_once(label) {
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing.x = 0.0;
                                if !before.is_empty() {
                                    ui.label(
                                        RichText::new(before)
                                            .font(theme::font_regular(TEXT_SM))
                                            .color(theme.ink_muted),
                                    );
                                }
                                let link_resp = ui
                                    .add(
                                        egui::Label::new(
                                            RichText::new(label)
                                                .font(theme::font_regular(TEXT_SM))
                                                .underline()
                                                .color(theme.primary),
                                        )
                                        .sense(Sense::click()),
                                    )
                                    .on_hover_cursor(CursorIcon::PointingHand);
                                if link_resp.clicked() {
                                    open_link(url);
                                }
                                if !after.is_empty() {
                                    ui.label(
                                        RichText::new(after)
                                            .font(theme::font_regular(TEXT_SM))
                                            .color(theme.ink_muted),
                                    );
                                }
                            });
                        } else {
                            if !subtitle.is_empty() {
                                ui.label(
                                    RichText::new(subtitle)
                                        .font(theme::font_regular(TEXT_SM))
                                        .color(theme.ink_muted),
                                );
                            }
                            let link_resp = ui
                                .add(
                                    egui::Label::new(
                                        RichText::new(label)
                                            .font(theme::font_regular(TEXT_SM))
                                            .color(theme.primary),
                                    )
                                    .sense(Sense::click()),
                                )
                                .on_hover_cursor(CursorIcon::PointingHand);
                            if link_resp.clicked() {
                                open_link(url);
                            }
                        }
                    } else {
                        ui.label(
                            RichText::new(subtitle)
                                .font(theme::font_regular(TEXT_SM))
                                .color(theme.ink_muted),
                        );
                    }
                }
            });

            ui.add_space(14.0);

            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 12.0;
                add_contents(ui)
            })
            .inner
        })
        .inner
}

pub fn aspect_crop_uv(img_size: Vec2, target_rect: Rect) -> Rect {
    if img_size.x <= 0.0 || img_size.y <= 0.0 || !target_rect.is_positive() {
        return FULL_UV;
    }
    let img_aspect = img_size.x / img_size.y;
    let rect_aspect = target_rect.width() / target_rect.height();
    if img_aspect > rect_aspect {
        let u_span = (rect_aspect / img_aspect).clamp(0.0, 1.0);
        let u0 = (1.0 - u_span) * 0.5;
        Rect::from_min_max(pos2(u0, 0.0), pos2(u0 + u_span, 1.0))
    } else {
        let v_span = (img_aspect / rect_aspect).clamp(0.0, 1.0);
        let v0 = (1.0 - v_span) * 0.5;
        Rect::from_min_max(pos2(0.0, v0), pos2(1.0, v0 + v_span))
    }
}

fn paint_textured_rounded(
    painter: &Painter,
    rect: Rect,
    radius: f32,
    tex_id: TextureId,
    uv: Rect,
    tint: Color32,
) {
    let max_r = (rect.width().min(rect.height()) * 0.5).max(0.0);
    let r = radius.clamp(0.0, max_r);
    if r <= 255.0 {
        painter.add(RectShape::filled(rect, cr_from_f32(r), tint).with_texture(tex_id, uv));
        return;
    }
    // CornerRadius stops at 255
    let mut mesh = Mesh::with_texture(tex_id);
    let arc_steps = 16usize;
    let map_uv = |p: Pos2| -> Pos2 {
        let tx = (p.x - rect.left()) / rect.width().max(1.0);
        let ty = (p.y - rect.top()) / rect.height().max(1.0);
        pos2(
            uv.left() + tx * uv.width(),
            uv.top() + ty * uv.height(),
        )
    };
    let c = rect.center();
    mesh.vertices.push(Vertex {
        pos: c,
        uv: map_uv(c),
        color: tint,
    });
    let corners = [
        pos2(rect.right() - r, rect.top() + r),
        pos2(rect.right() - r, rect.bottom() - r),
        pos2(rect.left() + r, rect.bottom() - r),
        pos2(rect.left() + r, rect.top() + r),
    ];
    for (ci, corner) in corners.iter().enumerate() {
        for k in 0..=arc_steps {
            let a = FRAC_PI_2 * (ci as f32 - 1.0 + k as f32 / arc_steps as f32);
            let p = pos2(corner.x + a.cos() * r, corner.y + a.sin() * r);
            mesh.vertices.push(Vertex {
                pos: p,
                uv: map_uv(p),
                color: tint,
            });
        }
    }
    let ring = (mesh.vertices.len() - 1) as u32;
    for i in 0..ring {
        mesh.indices.extend_from_slice(&[0, 1 + i, 1 + (i + 1) % ring]);
    }
    painter.add(Shape::mesh(mesh));
}

const COVER_FADE_SECS: f32 = 0.15;

pub fn draw_cover(
    ui: &Ui,
    assets: &mut Assets,
    theme: &Theme,
    rect: Rect,
    source: &str,
    fallback: &str,
    radius: f32,
) {
    if !rect.is_positive() || !ui.is_rect_visible(rect) {
        return;
    }
    let max_r = rect.width().min(rect.height()) * 0.5;
    let r = radius.clamp(0.0, max_r);

    if r <= 255.0 {
        ui.painter()
            .rect_filled(rect, cr_from_f32(r), theme.surface3);
    } else {
        ui.painter()
            .circle_filled(rect.center(), r, theme.surface3);
    }

    let cover = assets.images.get(ui.ctx(), source, rect.width().min(rect.height()));
    let shown = cover.map_or(0.0, |c| if theme.reduce_motion { 1.0 } else { (c.age / COVER_FADE_SECS).min(1.0) });
    if shown < 1.0 {
        let icon_name = if fallback.is_empty() { "music" } else { fallback };
        let icon_size = (rect.width().min(rect.height()) * 0.4).max(12.0);
        let icon_rect = Rect::from_center_size(rect.center(), vec2(icon_size, icon_size));
        draw_icon(ui, assets, icon_rect, icon_name, theme.ink_muted);
    }
    if let Some(cover) = cover {
        let uv = aspect_crop_uv(cover.size, rect);
        paint_textured_rounded(ui.painter(), rect, r, cover.id, uv, Color32::WHITE.gamma_multiply(shown));
        if shown < 1.0 {
            ui.ctx().request_repaint();
        }
    }
}

pub fn draw_blurred_backdrop(
    ui: &Ui,
    assets: &mut Assets,
    rect: Rect,
    source: &str,
    opacity: f32,
    radius: f32,
    base: Color32,
) {
    if !rect.is_positive() || !ui.is_rect_visible(rect) || opacity <= 0.0 {
        return;
    }
    if let Some(cover) = assets.images.get_backdrop(ui.ctx(), source) {
        let uv = aspect_crop_uv(cover.size, rect);
        let tint = Color32::WHITE.gamma_multiply(opacity.clamp(0.0, 1.0));
        paint_textured_rounded(ui.painter(), rect, radius, cover.id, uv, tint);
        // soft edges, the blur alone leaves them hard
        let fade = |len: f32| {
            let at = |px: f32| (px / len.max(1.0)).min(0.5);
            let c = |a: f32| theme::alpha(base, a);
            [
                (0.0, c(0.33)), (at(8.0), c(0.16)), (at(16.0), c(0.06)), (at(28.0), c(0.0)),
                (1.0 - at(28.0), c(0.0)), (1.0 - at(16.0), c(0.06)), (1.0 - at(8.0), c(0.16)), (1.0, c(0.33)),
            ]
        };
        draw_vertical_gradient_stops(ui.painter(), rect, &fade(rect.height()), radius);
        draw_horizontal_gradient_stops(ui.painter(), rect, &fade(rect.width()), radius);
    }
}

pub fn draw_mosaic(
    ui: &Ui,
    assets: &mut Assets,
    theme: &Theme,
    rect: Rect,
    covers: &[String],
    fallback: &str,
    radius: f32,
) {
    if !rect.is_positive() || !ui.is_rect_visible(rect) {
        return;
    }
    let fb = if fallback.is_empty() {
        "list-music"
    } else {
        fallback
    };
    if covers.len() < 4 {
        let first = covers.first().map(|s| s.as_str()).unwrap_or("");
        draw_cover(ui, assets, theme, rect, first, fb, radius);
    } else {
        let gap = 2.0;
        let cw = ((rect.width() - gap) * 0.5).max(1.0);
        let ch = ((rect.height() - gap) * 0.5).max(1.0);
        for (idx, src) in covers.iter().take(4).enumerate() {
            let col = (idx % 2) as f32;
            let row = (idx / 2) as f32;
            let cell = Rect::from_min_size(
                pos2(rect.left() + col * (cw + gap), rect.top() + row * (ch + gap)),
                vec2(cw, ch),
            );
            draw_cover(ui, assets, theme, cell, src, "music", theme.radius);
        }
    }
}

pub fn source_badge(ui: &mut Ui, theme: &Theme, source: &str) -> Response {
    let (label, color) = theme::source_badge_info(source, theme);
    let galley = layout_tracked_singleline(ui.painter(), label, theme::font_bold(10.0), color, 0.4);
    let desired = vec2(galley.size().x + 10.0, 18.0);
    let (rect, resp) = ui.allocate_exact_size(desired, Sense::hover());

    if ui.is_rect_visible(rect) {
        let r = if theme.radius > 0.0 { 3.0 } else { 0.0 };
        ui.painter()
            .rect_filled(rect, cr_from_f32(r), theme::alpha(color, 0.14));
        let pos = pos2(
            rect.center().x - galley.size().x * 0.5,
            rect.center().y - galley.size().y * 0.5,
        );
        ui.painter().galley(pos, galley, color);
    }

    resp
}

pub fn playing_bars(
    ui: &mut Ui,
    theme: &Theme,
    running: bool,
    live_levels: Option<&[f32]>,
) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(13.0, 12.0), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return resp;
    }

    let now = ui.input(|i| i.time) as f32;
    let use_live = running && live_levels.is_some_and(|l| !l.is_empty());

    for idx in 0..3usize {
        let bh = if use_live {
            let lvl = live_levels
                .and_then(|l| l.get(idx))
                .copied()
                .unwrap_or(0.0)
                .clamp(0.0, 1.0);
            3.0 + 9.0 * lvl
        } else if running {
            let half_period = (260 + idx * 90) as f32 / 1000.0;
            let phase = (now / half_period) % 2.0;
            let tri = if phase <= 1.0 { phase } else { 2.0 - phase };
            3.0 + 9.0 * tri
        } else {
            4.0
        };

        let x = rect.left() + (idx as f32) * 5.0;
        let bar_rect = Rect::from_min_max(pos2(x, rect.bottom() - bh), pos2(x + 3.0, rect.bottom()));
        ui.painter()
            .rect_filled(bar_rect, CornerRadius::same(1), theme.primary);
    }

    if running && !use_live {
        ui.ctx().request_repaint();
    }

    resp
}

#[allow(clippy::too_many_arguments)]
pub fn visualizer_bars(
    painter: &Painter,
    _theme: &Theme,
    rect: Rect,
    levels: &[f32],
    count: usize,
    top_color: Color32,
    bottom_color: Color32,
    mirrored: bool,
    opacity: f32,
) {
    const ARC: usize = 4;
    const RING: usize = 4 * (ARC + 1);
    const SPACING: f32 = 3.0;

    let opacity = opacity.clamp(0.0, 1.0);
    if count == 0 || !rect.is_positive() || opacity <= 0.001 {
        return;
    }
    let w = rect.width();
    let h = rect.height();
    let bar = (w - (count.saturating_sub(1) as f32) * SPACING) / (count as f32);
    if bar <= 0.0 {
        return;
    }

    let [tr, tg, tb, ta] = top_color.to_srgba_unmultiplied();
    let [br, bg, bb, ba] = bottom_color.to_srgba_unmultiplied();
    let top_f = [
        tr as f32 / 255.0,
        tg as f32 / 255.0,
        tb as f32 / 255.0,
        ta as f32 / 255.0,
    ];
    let bot_f = [
        br as f32 / 255.0,
        bg as f32 / 255.0,
        bb as f32 / 255.0,
        ba as f32 / 255.0,
    ];

    let mut mesh = Mesh::default();
    mesh.vertices.reserve(count * (1 + 2 * RING));
    mesh.indices.reserve(count * RING * 9);

    let put = |verts: &mut Vec<Vertex>, x: f32, y: f32, rgba: [f32; 4], edge_a: f32| {
        let a = (edge_a * rgba[3] * opacity).clamp(0.0, 1.0);
        verts.push(Vertex {
            pos: pos2(x, y),
            uv: WHITE_UV,
            color: Color32::from_rgba_premultiplied(
                (rgba[0] * a * 255.0).round() as u8,
                (rgba[1] * a * 255.0).round() as u8,
                (rgba[2] * a * 255.0).round() as u8,
                (a * 255.0).round() as u8,
            ),
        });
    };

    for b in 0..count {
        let level = levels.get(b).copied().unwrap_or(0.0).max(0.0);
        let bh = (level * h).max(2.0);
        let x0 = rect.left() + b as f32 * (bar + SPACING);
        let y0 = rect.top() + if mirrored { (h - bh) * 0.5 } else { h - bh };
        let r = (bar * 0.5).min(3.0).min(bh * 0.5);

        let colour = |y: f32| -> [f32; 4] {
            let t = ((y - y0) / bh).clamp(0.0, 1.0);
            [
                top_f[0] + (bot_f[0] - top_f[0]) * t,
                top_f[1] + (bot_f[1] - top_f[1]) * t,
                top_f[2] + (bot_f[2] - top_f[2]) * t,
                top_f[3] + (bot_f[3] - top_f[3]) * t,
            ]
        };

        let first = mesh.vertices.len() as u32;
        put(
            &mut mesh.vertices,
            x0 + bar * 0.5,
            y0 + bh * 0.5,
            colour(y0 + bh * 0.5),
            1.0,
        );

        let cx = [x0 + bar - r, x0 + bar - r, x0 + r, x0 + r];
        let cy = [y0 + r, y0 + bh - r, y0 + bh - r, y0 + r];

        for edge in 0..2 {
            let grow = if edge == 0 { -0.5 } else { 0.5 };
            let edge_a = if edge == 0 { 1.0 } else { 0.0 };
            for c in 0..4 {
                for k in 0..=ARC {
                    let a = FRAC_PI_2 * (c as f32 - 1.0 + k as f32 / ARC as f32);
                    let px = cx[c] + a.cos() * (r + grow);
                    let py = cy[c] + a.sin() * (r + grow);
                    put(&mut mesh.vertices, px, py, colour(py), edge_a);
                }
            }
        }

        let in_start = first + 1;
        let out_start = in_start + RING as u32;
        for k in 0..RING as u32 {
            let k1 = (k + 1) % RING as u32;
            mesh.indices.extend_from_slice(&[
                first,
                in_start + k,
                in_start + k1,
                in_start + k,
                out_start + k,
                in_start + k1,
                in_start + k1,
                out_start + k,
                out_start + k1,
            ]);
        }
    }

    painter.add(Shape::mesh(mesh));
}

pub fn like_button(
    ui: &mut Ui,
    assets: &mut Assets,
    theme: &Theme,
    liked: bool,
    size: f32,
) -> Response {
    let side = size + 16.0;
    let (rect, mut resp) = ui.allocate_exact_size(vec2(side, side), Sense::click());
    if resp.hovered() {
        resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    }
    let tip = if liked {
        "Remove from Liked Songs"
    } else {
        "Save to Liked Songs"
    };
    resp = resp.on_hover_text(tip);

    let pop_key = resp.id.with("like_pop_t");
    let now = ui.input(|i| i.time);
    if resp.clicked() && !liked && !theme.reduce_motion {
        ui.data_mut(|d| d.insert_temp(pop_key, now));
    }

    let mut scale = 1.0f32;
    if !theme.reduce_motion {
        if let Some(start) = ui.data(|d| d.get_temp::<f64>(pop_key)) {
            let half = (theme.fast_secs() * 1.6).max(0.01) as f64;
            let elapsed = now - start;
            if elapsed >= 0.0 && elapsed < half {
                let t = (elapsed / half) as f32;
                scale = 0.8 + (1.15 - 0.8) * t;
                ui.ctx().request_repaint();
            } else if elapsed >= half && elapsed < half * 2.0 {
                let t = ((elapsed - half) / half) as f32;
                scale = 1.15 + (1.0 - 1.15) * t;
                ui.ctx().request_repaint();
            } else {
                ui.data_mut(|d| d.remove::<f64>(pop_key));
            }
        }
    }

    if ui.is_rect_visible(rect) {
        let hovered = resp.hovered();
        let pressed = resp.is_pointer_button_down_on();
        let focused = resp.has_focus();

        let hov_t = ui
            .ctx()
            .animate_bool_with_time(resp.id.with("hov"), hovered, theme.fast_secs());
        let prs_t = ui
            .ctx()
            .animate_bool_with_time(resp.id.with("prs"), pressed, theme.fast_secs());

        let bg = theme::lerp_color(Color32::TRANSPARENT, theme.surface3, hov_t);
        let bg = theme::lerp_color(bg, theme.surface4, prs_t);
        let stroke = if focused {
            Stroke::new(2.0, theme.primary)
        } else {
            Stroke::NONE
        };
        if bg != Color32::TRANSPARENT || stroke != Stroke::NONE {
            ui.painter()
                .rect(rect, cr_from_f32(theme.radius), bg, stroke, StrokeKind::Inside);
        }

        let icon_color = if liked {
            theme.primary
        } else if hovered {
            theme.ink
        } else {
            theme.ink_secondary
        };
        let glyph = if liked { "heart-fill" } else { "heart" };
        let scaled = size * scale;
        let icon_rect = Rect::from_center_size(rect.center(), vec2(scaled, scaled));
        draw_icon(ui, assets, icon_rect, glyph, icon_color);
    }

    resp
}

pub fn omenu_frame(theme: &Theme) -> Frame {
    Frame::NONE
        .fill(theme.surface3)
        .stroke(Stroke::new(1.0, theme.border_strong))
        .corner_radius(theme.corner_radius_large())
        .inner_margin(Margin::same(6))
}

#[allow(clippy::too_many_arguments)]
pub fn omenu_item(
    ui: &mut Ui,
    assets: &mut Assets,
    theme: &Theme,
    text: &str,
    glyph: Option<&str>,
    checked: bool,
    danger: bool,
    enabled: bool,
) -> Response {
    let w = ui.available_width().max(236.0);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, mut resp) = ui.allocate_exact_size(vec2(w, 34.0), sense);
    if enabled && resp.hovered() {
        resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    }

    if ui.is_rect_visible(rect) {
        if enabled && (resp.hovered() || resp.has_focus()) {
            let bg = if danger {
                theme::alpha(theme.danger, 0.16)
            } else {
                theme.surface4
            };
            ui.painter().rect_filled(rect, cr_from_f32(theme.radius), bg);
        }

        let mut x = rect.left() + 12.0;
        let cy = rect.center().y;
        let active_glyph = if checked {
            Some("check")
        } else {
            glyph.filter(|g| !g.is_empty())
        };
        if let Some(g) = active_glyph {
            let icon_color = if danger {
                theme.danger
            } else if checked {
                theme.primary
            } else {
                theme.ink_secondary
            };
            let icon_rect = Rect::from_center_size(pos2(x + 7.5, cy), vec2(15.0, 15.0));
            draw_icon(ui, assets, icon_rect, g, icon_color);
        }
        // room for the check mark, so the choices line up
        if active_glyph.is_some() || enabled {
            x += 15.0 + 10.0;
        }

        let text_color = if !enabled {
            theme.ink_muted
        } else if danger {
            theme.danger
        } else {
            theme.ink
        };
        let font = if enabled {
            theme::font_regular(TEXT)
        } else {
            theme::font_bold(TEXT_XS)
        };
        let max_text_w = (rect.right() - x - 12.0).max(16.0);
        let mut job = LayoutJob::single_section(
            text.to_owned(),
            TextFormat {
                font_id: font,
                color: text_color,
                ..Default::default()
            },
        );
        job.wrap.max_width = max_text_w;
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        let galley = ui.painter().layout_job(job);
        ui.painter()
            .galley(pos2(x, cy - galley.size().y * 0.5), galley, text_color);
    }

    resp
}

pub fn omenu_separator(ui: &mut Ui, theme: &Theme) {
    let w = ui.available_width().max(16.0);
    let (rect, _) = ui.allocate_exact_size(vec2(w, 9.0), Sense::hover());
    if ui.is_rect_visible(rect) {
        let y = rect.center().y;
        ui.painter()
            .hline(rect.x_range(), y, Stroke::new(1.0, theme.border));
    }
}

pub fn draw_snow_mesh(painter: &Painter, origin: Pos2, mesh: &orang_core::snow::SnowMesh) {
    if mesh.vertices.is_empty() || mesh.indices.is_empty() {
        return;
    }
    let mut egui_mesh = Mesh::default();
    egui_mesh.vertices.reserve(mesh.vertices.len());
    for v in &mesh.vertices {
        egui_mesh.vertices.push(Vertex {
            pos: pos2(origin.x + v.x, origin.y + v.y),
            uv: WHITE_UV,
            color: Color32::from_rgba_premultiplied(v.r, v.g, v.b, v.a),
        });
    }
    egui_mesh.indices.extend_from_slice(&mesh.indices);
    painter.add(Shape::mesh(egui_mesh));
}

fn eval_gradient_stops(stops: &[(f32, Color32)], t: f32) -> Color32 {
    if stops.is_empty() {
        return Color32::TRANSPARENT;
    }
    if stops.len() == 1 || t <= stops[0].0 {
        return stops[0].1;
    }
    for pair in stops.windows(2) {
        let (t0, c0) = pair[0];
        let (t1, c1) = pair[1];
        if t <= t1 {
            let span = (t1 - t0).max(1e-6);
            return theme::lerp_color(c0, c1, ((t - t0) / span).clamp(0.0, 1.0));
        }
    }
    stops[stops.len() - 1].1
}

pub fn draw_vertical_gradient(
    painter: &Painter,
    rect: Rect,
    top_color: Color32,
    bottom_color: Color32,
    rounding: f32,
) {
    draw_vertical_gradient_stops(painter, rect, &[(0.0, top_color), (1.0, bottom_color)], rounding);
}

pub fn draw_vertical_gradient_stops(
    painter: &Painter,
    rect: Rect,
    stops: &[(f32, Color32)],
    rounding: f32,
) {
    if !rect.is_positive() || stops.is_empty() {
        return;
    }
    let r = rounding.clamp(0.0, rect.width().min(rect.height()) * 0.5);
    let mut mesh = Mesh::default();

    if r <= 0.5 {
        let mut sorted: Vec<(f32, Color32)> = stops.to_vec();
        sorted.sort_by(|a, b| a.0.total_cmp(&b.0));
        if sorted[0].0 > 0.0 {
            sorted.insert(0, (0.0, sorted[0].1));
        }
        if sorted.last().unwrap().0 < 1.0 {
            sorted.push((1.0, sorted.last().unwrap().1));
        }
        for &(t, c) in &sorted {
            let y = rect.top() + rect.height() * t.clamp(0.0, 1.0);
            mesh.vertices.push(Vertex {
                pos: pos2(rect.left(), y),
                uv: WHITE_UV,
                color: c,
            });
            mesh.vertices.push(Vertex {
                pos: pos2(rect.right(), y),
                uv: WHITE_UV,
                color: c,
            });
        }
        for i in 0..(sorted.len().saturating_sub(1)) as u32 {
            let a = i * 2;
            mesh.indices
                .extend_from_slice(&[a, a + 1, a + 2, a + 1, a + 3, a + 2]);
        }
        painter.add(Shape::mesh(mesh));
        return;
    }

    let color_at_y = |y: f32| -> Color32 {
        let t = ((y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0);
        eval_gradient_stops(stops, t)
    };
    let c = rect.center();
    mesh.vertices.push(Vertex {
        pos: c,
        uv: WHITE_UV,
        color: color_at_y(c.y),
    });
    let arc_steps = 6usize;
    let corners = [
        pos2(rect.right() - r, rect.top() + r),
        pos2(rect.right() - r, rect.bottom() - r),
        pos2(rect.left() + r, rect.bottom() - r),
        pos2(rect.left() + r, rect.top() + r),
    ];
    for (ci, corner) in corners.iter().enumerate() {
        for k in 0..=arc_steps {
            let a = FRAC_PI_2 * (ci as f32 - 1.0 + k as f32 / arc_steps as f32);
            let p = pos2(corner.x + a.cos() * r, corner.y + a.sin() * r);
            mesh.vertices.push(Vertex {
                pos: p,
                uv: WHITE_UV,
                color: color_at_y(p.y),
            });
        }
    }
    let ring = (mesh.vertices.len() - 1) as u32;
    for i in 0..ring {
        mesh.indices.extend_from_slice(&[0, 1 + i, 1 + (i + 1) % ring]);
    }
    painter.add(Shape::mesh(mesh));
}

pub fn draw_horizontal_gradient(
    painter: &Painter,
    rect: Rect,
    left_color: Color32,
    right_color: Color32,
    rounding: f32,
) {
    draw_horizontal_gradient_stops(
        painter,
        rect,
        &[(0.0, left_color), (1.0, right_color)],
        rounding,
    );
}

pub fn draw_horizontal_gradient_stops(
    painter: &Painter,
    rect: Rect,
    stops: &[(f32, Color32)],
    rounding: f32,
) {
    if !rect.is_positive() || stops.is_empty() {
        return;
    }
    let r = rounding.clamp(0.0, rect.width().min(rect.height()) * 0.5);
    let mut mesh = Mesh::default();

    if r <= 0.5 {
        let mut sorted: Vec<(f32, Color32)> = stops.to_vec();
        sorted.sort_by(|a, b| a.0.total_cmp(&b.0));
        if sorted[0].0 > 0.0 {
            sorted.insert(0, (0.0, sorted[0].1));
        }
        if sorted.last().unwrap().0 < 1.0 {
            sorted.push((1.0, sorted.last().unwrap().1));
        }
        for &(t, c) in &sorted {
            let x = rect.left() + rect.width() * t.clamp(0.0, 1.0);
            mesh.vertices.push(Vertex {
                pos: pos2(x, rect.top()),
                uv: WHITE_UV,
                color: c,
            });
            mesh.vertices.push(Vertex {
                pos: pos2(x, rect.bottom()),
                uv: WHITE_UV,
                color: c,
            });
        }
        for i in 0..(sorted.len().saturating_sub(1)) as u32 {
            let a = i * 2;
            mesh.indices
                .extend_from_slice(&[a, a + 1, a + 2, a + 1, a + 3, a + 2]);
        }
        painter.add(Shape::mesh(mesh));
        return;
    }

    let color_at_x = |x: f32| -> Color32 {
        let t = ((x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
        eval_gradient_stops(stops, t)
    };
    let c = rect.center();
    mesh.vertices.push(Vertex {
        pos: c,
        uv: WHITE_UV,
        color: color_at_x(c.x),
    });
    let arc_steps = 6usize;
    let corners = [
        pos2(rect.right() - r, rect.top() + r),
        pos2(rect.right() - r, rect.bottom() - r),
        pos2(rect.left() + r, rect.bottom() - r),
        pos2(rect.left() + r, rect.top() + r),
    ];
    for (ci, corner) in corners.iter().enumerate() {
        for k in 0..=arc_steps {
            let a = FRAC_PI_2 * (ci as f32 - 1.0 + k as f32 / arc_steps as f32);
            let p = pos2(corner.x + a.cos() * r, corner.y + a.sin() * r);
            mesh.vertices.push(Vertex {
                pos: p,
                uv: WHITE_UV,
                color: color_at_x(p.x),
            });
        }
    }
    let ring = (mesh.vertices.len() - 1) as u32;
    for i in 0..ring {
        mesh.indices.extend_from_slice(&[0, 1 + i, 1 + (i + 1) % ring]);
    }
    painter.add(Shape::mesh(mesh));
}

pub fn draw_soft_shadow(
    painter: &Painter,
    rect: Rect,
    radius: f32,
    offset_y: f32,
    blur: f32,
    color: Color32,
) {
    if !rect.is_positive() || color == Color32::TRANSPARENT {
        return;
    }
    let shifted = rect.translate(vec2(0.0, offset_y));
    painter.add(RectShape::filled(shifted, cr_from_f32(radius), color).with_blur_width(blur.max(0.0)));
}

pub fn open_link(target: &str) {
    #[cfg(windows)]
    crate::win::open(target);
    #[cfg(not(windows))]
    let _ = open::that_detached(target);
}

#[cfg(all(test, unix))]
mod tests {
    use std::time::{Duration, Instant};

    /// runs in its own process, which finds a slow browser first
    #[test]
    fn links_open_without_waiting() {
        if let Ok(dir) = std::env::var("ORANG_SLOW_BROWSER") {
            let start = Instant::now();
            super::open_link("https://example.com/a?b=1&c=2");
            assert!(start.elapsed() < Duration::from_secs(1), "{:?}", start.elapsed());
            let seen = std::path::Path::new(&dir).join("seen");
            while !seen.exists() {
                assert!(start.elapsed() < Duration::from_secs(3), "the browser never started");
                std::thread::sleep(Duration::from_millis(20));
            }
            std::thread::sleep(Duration::from_millis(100));
            assert_eq!(std::fs::read_to_string(seen).unwrap(), "https://example.com/a?b=1&c=2");
            return;
        }
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("orang-link-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for name in ["xdg-open", "open"] {
            let bin = dir.join(name);
            std::fs::write(&bin, format!("#!/bin/sh\nprintf %s \"$1\" > '{}'\nexec /usr/bin/sleep 4\n", dir.join("seen").display())).unwrap();
            std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["widgets::tests::links_open_without_waiting", "--exact"])
            .env("ORANG_SLOW_BROWSER", &dir)
            .env("PATH", &dir)
            .output()
            .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
    }
}
