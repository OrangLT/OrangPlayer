use crate::app::Ctx;
use crate::state::{TrackContext, UiAction};
use crate::theme::{self, TEXT, TEXT_SM, TEXT_XS};
use crate::widgets;
use eframe::egui::{
    self, epaint::text::{LayoutJob, TextFormat}, Align, Color32, CursorIcon, FontId, Galley, Layout, Painter, Rect, ScrollArea,
    Sense, UiBuilder, pos2, vec2,
};
use orang_core::tracks::Track;
use std::sync::Arc;

#[derive(Default)]
pub struct CardResponse {
    pub clicked: bool,
    pub play: bool,
}

pub fn text_galley(painter: &Painter, text: &str, font: FontId, color: Color32, max_width: f32, max_rows: usize, letter_spacing: f32) -> Arc<Galley> {
    let mut job = LayoutJob::single_section(
        text.to_owned(),
        TextFormat { font_id: font, color, extra_letter_spacing: letter_spacing, ..Default::default() },
    );
    job.break_on_newline = false;
    job.wrap.max_width = max_width.max(1.0);
    job.wrap.max_rows = max_rows.max(1);
    job.wrap.break_anywhere = max_rows <= 1;
    painter.layout_job(job)
}

/// paint it at `center_x - galley.rect.center().x`
pub fn text_galley_centered(painter: &Painter, text: &str, font: FontId, color: Color32, max_width: f32) -> Arc<Galley> {
    let mut job = LayoutJob::single_section(text.to_owned(), TextFormat { font_id: font, color, ..Default::default() });
    job.break_on_newline = false;
    job.wrap.max_width = max_width.max(1.0);
    job.halign = Align::Center;
    painter.layout_job(job)
}

pub fn text_galley_elide_middle(painter: &Painter, text: &str, font: FontId, color: Color32, max_width: f32) -> Arc<Galley> {
    let whole = painter.layout_no_wrap(text.to_owned(), font.clone(), color);
    if whole.size().x <= max_width {
        return whole;
    }
    let chars: Vec<char> = text.chars().collect();
    let build = |keep: usize| {
        let head: String = chars[..keep.div_ceil(2)].iter().collect();
        let tail: String = chars[chars.len() - keep / 2..].iter().collect();
        painter.layout_no_wrap(format!("{head}...{tail}"), font.clone(), color)
    };
    let (mut lo, mut hi) = (0usize, chars.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if build(mid).size().x <= max_width {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    build(lo)
}

pub fn black(alpha: f32) -> Color32 {
    Color32::from_black_alpha((alpha * 255.0).round() as u8)
}

#[allow(clippy::too_many_arguments)]
pub fn card(ui: &mut egui::Ui, cx: &mut Ctx, art: &str, title: &str, subtitle: &str, fallback: &str, round: bool, width: f32) -> CardResponse {
    let theme = cx.theme;
    let (rect, resp) = ui.allocate_exact_size(vec2(width, width + 58.0), Sense::click());
    let hot = ui.rect_contains_pointer(rect.intersect(ui.clip_rect()));
    let lift = ui.ctx().animate_bool_with_time_and_easing(resp.id.with("lift"), hot, theme.normal_secs(), theme::ease_out_cubic);
    let lin = ui.ctx().animate_bool_with_time(resp.id.with("lin"), hot, theme.normal_secs());
    let body_y = -4.0 * lift;
    let body = Rect::from_min_size(rect.min + vec2(0.0, body_y), vec2(width, width));
    let radius = if round { width / 2.0 } else { theme.radius_large };

    // registered after the card, so it wins the click
    let pr = Rect::from_min_size(
        pos2(body.right() - 44.0 - 10.0, body.bottom() - 44.0 - 10.0 + 8.0 * (1.0 - lift)),
        vec2(44.0, 44.0),
    );
    let play_resp = ui.interact(pr, resp.id.with("play"), Sense::CLICK);
    if hot {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    widgets::follow_focus(&resp);
    if ui.is_rect_visible(rect) {
        let shadow_alpha = match (theme.dark, hot) {
            (true, true) => 0.55,
            (true, false) => 0.35,
            (false, true) => 0.22,
            (false, false) => 0.1,
        };
        widgets::draw_soft_shadow(ui.painter(), body, radius, if hot { 12.0 } else { 4.0 }, 12.0 + 16.0 * lin, black(shadow_alpha));
        if fallback == "heart-fill" {
            widgets::draw_horizontal_gradient(ui.painter(), body, Color32::from_rgb(0xff, 0x7f, 0x00), Color32::from_rgb(0xff, 0x55, 0x00), radius);
            widgets::draw_icon(ui, cx.assets, Rect::from_center_size(body.center(), vec2(width * 0.33, width * 0.33)), fallback, Color32::WHITE);
        } else {
            widgets::draw_cover(ui, cx.assets, theme, body, art, fallback, radius);
        }

        widgets::focus_ring(ui, theme, &resp.clone().with_new_rect(body), egui::CornerRadius::same(radius as u8));
        // an orange ring is lost on an orange cover
        if resp.has_focus() {
            ui.painter().rect_stroke(body.shrink(2.0), radius - 2.0, egui::Stroke::new(2.0, theme.surface0), egui::StrokeKind::Inside);
        }

        let dy = if hot { 4.0 } else { 0.0 };
        for (text, off, font, color) in [
            (title, 10.0, theme::font_semibold(TEXT), theme.ink),
            (subtitle, 30.0, theme::font_regular(TEXT_SM), theme.ink_muted),
        ] {
            if text.is_empty() {
                continue;
            }
            let g = text_galley(ui.painter(), text, font, color, width, 1, 0.0);
            let x = if round { rect.left() + (width - g.size().x) / 2.0 } else { rect.left() };
            ui.painter().galley(pos2(x, body.bottom() + off + dy), g, color);
        }

        if lin > 0.0 {
            let scale = if play_resp.is_pointer_button_down_on() { 0.94 } else { 1.0 };
            let bg = if play_resp.hovered() { theme.primary_hover } else { theme.primary };
            ui.painter().circle_filled(pr.center(), 22.0 * scale, bg.gamma_multiply(lin));
            let icon = Rect::from_center_size(pr.center() + vec2(1.0 * scale, 0.0), vec2(18.0, 18.0) * scale);
            widgets::draw_icon(ui, cx.assets, icon, "play-fill", theme.ink_on_primary.gamma_multiply(lin));
        }
    }

    CardResponse { clicked: resp.clicked(), play: play_resp.clicked() }
}

pub struct CardItem {
    pub art: String,
    pub title: String,
    pub subtitle: String,
}

pub enum CardEvent {
    Opened(usize),
    Played(usize),
}

pub fn card_row(ui: &mut egui::Ui, cx: &mut Ctx, id_salt: &str, items: &[CardItem], round: bool) -> Option<CardEvent> {
    let mut event = None;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 250.0), Sense::hover());
    let mut inner = ui.new_child(UiBuilder::new().max_rect(rect).layout(Layout::left_to_right(Align::Min)));
    // a wheel moves the row sideways, a trackpad can do that itself
    let wheel_id = egui::Id::unique("last_scroll_was_a_wheel");
    let wheel = ui.input(|i| i.events.iter().rev().find_map(|e| if let egui::Event::MouseWheel { unit, .. } = e { Some(*unit != egui::MouseWheelUnit::Point) } else { None }));
    let wheel = wheel.or_else(|| ui.data(|d| d.get_temp(wheel_id))).unwrap_or(false);
    ui.data_mut(|d| d.insert_temp(wheel_id, wheel));
    inner.style_mut().always_scroll_the_only_direction = wheel;
    ScrollArea::horizontal().id_salt(id_salt).auto_shrink([false, false]).show(&mut inner, |ui| {
        ui.spacing_mut().item_spacing = vec2(16.0, 0.0);
        ui.horizontal(|ui| {
            for (i, item) in items.iter().enumerate() {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    let r = card(ui, cx, &item.art, &item.title, &item.subtitle, "disc-3", round, 180.0);
                    if r.play {
                        event = Some(CardEvent::Played(i));
                    } else if r.clicked {
                        event = Some(CardEvent::Opened(i));
                    }
                });
            }
        });
    });
    event
}

/// true when activated
pub fn video_row(ui: &mut egui::Ui, cx: &mut Ctx, track: &Track, context: &TrackContext, width: f32) -> bool {
    let theme = cx.theme;
    let key = track.key();
    let current = !key.is_empty() && cx.snap.track.as_ref().map(|t| t.key()) == Some(key.clone());
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 116.0), Sense::click());
    let hover = ui.rect_contains_pointer(rect.intersect(ui.clip_rect()));
    let mut activated = false;
    let menu_pos = |r: &egui::Response| r.interact_pointer_pos().unwrap_or(rect.center());

    if resp.secondary_clicked() {
        cx.ui.push(UiAction::OpenTrackMenu { track: track.clone(), context: context.clone(), pos: menu_pos(&resp) });
    } else if resp.clicked() && !resp.double_clicked() {
        if current {
            cx.core.player.toggle_pause();
        } else {
            activated = true;
        }
    }

    widgets::follow_focus(&resp);
    if ui.is_rect_visible(rect) {
        let bg = if resp.is_pointer_button_down_on() {
            theme.surface4
        } else if hover {
            theme.surface3
        } else {
            Color32::TRANSPARENT
        };
        if bg != Color32::TRANSPARENT {
            ui.painter().rect_filled(rect, theme.corner_radius_large(), bg);
        }
        widgets::focus_ring(ui, theme, &resp, theme.corner_radius_large());

        let thumb = Rect::from_min_size(rect.min + vec2(8.0, 8.5), vec2(176.0, 99.0));
        widgets::draw_cover(ui, cx.assets, theme, thumb, &track.art, "video", theme.radius_large);
        if track.duration > 0.0 {
            let g = ui.painter().layout_no_wrap(orang_core::tracks::format_time(track.duration), theme::font_semibold(TEXT_XS), Color32::WHITE);
            let w = g.size().x + 10.0;
            let b = Rect::from_min_size(pos2(thumb.right() - 6.0 - w, thumb.bottom() - 6.0 - 18.0), vec2(w, 18.0));
            ui.painter().rect_filled(b, 4.0, black(0.78));
            ui.painter().galley(b.center() - g.size() / 2.0, g, Color32::WHITE);
        }

        let col_w = (width - 304.0).max(0.0);
        let x = rect.left() + 200.0;
        let mut y = rect.top() + 10.0;
        let title_color = if current { theme.primary } else { theme.ink };
        let g = text_galley(ui.painter(), &track.display_title(), theme::font_semibold(TEXT + 1.0), title_color, col_w, 2, 0.0);
        let h = g.size().y;
        ui.painter().galley(pos2(x, y), g, title_color);
        y += h + 4.0;
        if !track.artist.is_empty() {
            let g = text_galley(ui.painter(), &track.artist, theme::font_regular(TEXT_SM), theme.ink_secondary, col_w, 1, 0.0);
            let h = g.size().y;
            ui.painter().galley(pos2(x, y), g, theme.ink_secondary);
            y += h + 4.0;
        }
        if !track.description.is_empty() {
            let g = text_galley(ui.painter(), &track.description, theme::font_regular(TEXT_SM), theme.ink_muted, col_w, 2, 0.0);
            ui.painter().galley(pos2(x, y), g, theme.ink_muted);
        }
    }

    if hover || current {
        let pr = Rect::from_center_size(thumb_center(rect), vec2(40.0, 40.0));
        let playing = current && !cx.snap.paused;
        let r = widgets::pinned(ui, UiBuilder::new().max_rect(pr), |ui| widgets::play_button(ui, cx.assets, theme, 40.0, playing, false, true));
        if r.clicked() {
            if current {
                cx.core.player.toggle_pause();
            } else {
                activated = true;
            }
        }
    }
    let liked = !track.source.is_empty() && cx.core.library.is_liked(&key);
    if !track.source.is_empty() && (hover || liked) {
        let lr = Rect::from_center_size(pos2(rect.right() - 88.0 + 16.0, rect.center().y), vec2(32.0, 32.0));
        let r = widgets::pinned(ui, UiBuilder::new().max_rect(lr), |ui| widgets::like_button(ui, cx.assets, theme, liked, 16.0));
        if r.clicked() {
            cx.core.library.set_liked(track, !liked);
        }
    }
    if hover {
        let er = Rect::from_center_size(pos2(rect.right() - 8.0 - 16.0, rect.center().y), vec2(32.0, 32.0));
        let r = widgets::pinned(ui, UiBuilder::new().max_rect(er), |ui| widgets::icon_button(ui, cx.assets, theme, "ellipsis", 16.0, None, false, "", true));
        if r.clicked() {
            cx.ui.push(UiAction::OpenTrackMenu { track: track.clone(), context: context.clone(), pos: menu_pos(&r) });
        }
    }
    activated
}

fn thumb_center(rect: Rect) -> egui::Pos2 {
    pos2(rect.left() + 8.0 + 88.0, rect.top() + 8.5 + 49.5)
}
