use crate::app::Ctx;
use crate::state::{ListKind, Page, PlaylistMenuTarget, UiAction};
use crate::theme::{self, TEXT, TEXT_LG, TEXT_SM, TEXT_XS};
use crate::widgets;
use eframe::egui::{self, Align, Color32, CursorIcon, FontId, Rect, Sense, Ui, UiBuilder, pos2, vec2};
use eframe::epaint::text::{LayoutJob, TextFormat};
use orang_core::tracks;
use std::sync::Arc;

pub(crate) fn lay(ui: &Ui, text: &str, font: FontId, color: Color32, max_w: f32, spacing: f32) -> Arc<egui::Galley> {
    let fmt = TextFormat { font_id: font, color, extra_letter_spacing: spacing, ..Default::default() };
    let mut job = LayoutJob::single_section(text.to_owned(), fmt);
    job.wrap.max_width = max_w.max(0.0);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    ui.painter().layout_job(job)
}

/// a fixed id, for controls that come and go
pub(crate) fn at_id<R>(ui: &mut Ui, salt: &str, rect: Rect, f: impl FnOnce(&mut Ui) -> R) -> R {
    let b = UiBuilder::new().max_rect(rect).id_salt(salt).layout(egui::Layout::top_down(Align::Min));
    widgets::pinned(ui, b, f)
}

pub(crate) fn at<R>(ui: &mut Ui, rect: Rect, f: impl FnOnce(&mut Ui) -> R) -> R {
    let b = UiBuilder::new().max_rect(rect).layout(egui::Layout::top_down(Align::Min));
    widgets::pinned(ui, b, f)
}

struct Entry {
    name: String,
    subtitle: String,
    covers: Vec<String>,
    pinned: bool,
    /// 0 own, 1 spotify, 2 youtube
    group: u8,
    kind: ListKind,
    target: PlaylistMenuTarget,
}

fn entries(cx: &Ctx) -> Vec<Entry> {
    let mut out = Vec::new();
    for p in cx.core.library.playlists() {
        out.push(Entry {
            subtitle: tracks::plural(p.count.max(0) as usize, "song", "songs"),
            covers: p.covers.clone(),
            pinned: p.pinned,
            group: 0,
            kind: ListKind::Playlist { id: p.id },
            target: PlaylistMenuTarget::Local { id: p.id, name: p.name.clone(), pinned: p.pinned, can_find_dupes: false },
            name: p.name,
        });
    }
    let image = |service: &str, uri: &str, picture: &str| -> Vec<String> {
        let img = cx.core.library.list_image(&tracks::list_id(service, uri, ""));
        let img = if img.is_empty() { picture.to_string() } else { img };
        if img.is_empty() { vec![] } else { vec![img] }
    };
    for p in cx.core.spotify.snapshot().playlists {
        let subtitle = if !p.subtitle.is_empty() {
            p.subtitle.clone()
        } else {
            format!(
                "{}{}",
                if p.owner == "spotify" { "By Spotify, " } else { "" },
                tracks::plural(p.count.max(0) as usize, "song", "songs")
            )
        };
        out.push(Entry {
            covers: image("spotify", &p.uri, &p.picture),
            subtitle,
            pinned: false,
            group: 1,
            kind: ListKind::Spotify { uri: p.uri.clone(), name: p.name.clone() },
            target: PlaylistMenuTarget::Remote { service: "spotify".into(), uri: p.uri, name: p.name.clone() },
            name: p.name,
        });
    }
    let yt = cx.core.youtube.snapshot();
    for p in yt.playlists.into_iter().chain(yt.albums) {
        let subtitle = if !p.subtitle.is_empty() {
            p.subtitle.clone()
        } else {
            tracks::plural(p.count.max(0) as usize, "song", "songs")
        };
        out.push(Entry {
            covers: image("youtube", &p.id, &p.picture),
            subtitle,
            pinned: false,
            group: 2,
            kind: ListKind::YouTube { uri: p.id.clone(), name: p.name.clone() },
            target: PlaylistMenuTarget::Remote { service: "youtube".into(), uri: p.id, name: p.name.clone() },
            name: p.name,
        });
    }
    out
}

struct Nav<'a> {
    glyph: &'a str,
    label: &'a str,
    selected: bool,
    badge: String,
    playing: bool,
}

fn nav_item(ui: &mut Ui, cx: &mut Ctx, rect: Rect, n: Nav, running: bool, levels: Option<&[f32]>) -> bool {
    let th = cx.theme;
    let resp = ui.interact(rect, ui.scope_id().with(("sidebar-nav", n.label)), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let hov = ui.ctx().animate_bool_with_time(resp.id.with("h"), resp.hovered(), th.fast_secs());
    let sel = ui.ctx().animate_bool_with_time(resp.id.with("s"), n.selected, th.fast_secs());
    let none = theme::alpha(th.surface3, 0.0);
    let bg = theme::lerp_color(theme::lerp_color(none, theme::alpha(th.surface3, 0.5), hov), th.surface3, sel);
    ui.painter().rect_filled(rect, th.corner_radius_large(), bg);
    widgets::focus_ring(ui, th, &resp, th.corner_radius_large());

    let cy = rect.center().y;
    let icon_color = if n.selected { th.primary } else { th.ink_secondary };
    widgets::draw_icon(ui, cx.assets, egui::Rect::from_center_size(pos2(rect.left() + 12.0 + 9.0, cy), vec2(18.0, 18.0)), n.glyph, icon_color);

    let mut right = rect.right() - 12.0;
    if n.playing {
        let r = Rect::from_min_size(pos2(right - 13.0, cy - 6.0), vec2(13.0, 12.0));
        at(ui, r, |ui| widgets::playing_bars(ui, th, running, levels));
        right -= 13.0 + 14.0;
    } else if !n.badge.is_empty() {
        let g = lay(ui, &n.badge, theme::font_regular(TEXT_XS), th.ink_muted, f32::INFINITY, 0.0);
        let w = g.size().x;
        ui.painter().galley(pos2(right - w, cy - g.size().y * 0.5), g, th.ink_muted);
        right -= w + 14.0;
    }
    let x = rect.left() + 12.0 + 18.0 + 14.0;
    let (font, color) = if n.selected {
        (theme::font_semibold(TEXT), th.ink)
    } else {
        (theme::font_medium(TEXT), th.ink_secondary)
    };
    let g = lay(ui, n.label, font, color, right - x, 0.0);
    ui.painter().galley(pos2(x, cy - g.size().y * 0.5), g, color);
    resp.clicked()
}

pub fn show(ui: &mut egui::Ui, cx: &mut Ctx) {
    let th = cx.theme;
    let full = ui.max_rect();
    let x0 = full.left() + 10.0;
    let w = full.width() - 20.0;
    let mut y = full.top();

    let page = cx.ui.current_page().clone();
    let running = !cx.snap.paused;
    let vis_on = cx.core.settings.lock().unwrap().visualizer;
    let live = running && vis_on;
    let levels: Vec<f32> = if live { cx.core.visualizer.levels(3, true) } else { vec![] };
    let lv: Option<&[f32]> = if live { Some(&levels) } else { None };
    let mut any_bars = false;

    let head = Rect::from_min_size(pos2(x0, y), vec2(w, 64.0));
    let resp = ui.interact(head, ui.scope_id().with("sidebar-head"), Sense::click());
    widgets::focus_ring(ui, th, &resp, th.corner_radius_large());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if resp.clicked() {
        cx.ui.push(UiAction::Navigate(Page::Home));
    }
    let cy = head.center().y;
    widgets::draw_logo(ui, cx.assets, Rect::from_min_size(pos2(x0 + 8.0, cy - 15.0), vec2(30.0, 30.0)));
    let g = lay(ui, "OrangPlayer", theme::font_bold(TEXT_LG + 1.0), th.ink, f32::INFINITY, -0.2);
    ui.painter().galley(pos2(x0 + 8.0 + 30.0 + 10.0, cy - g.size().y * 0.5), g, th.ink);
    y += 64.0 + 2.0;

    let scanning = cx.core.library.scanning();
    let active = cx.core.downloads.active();
    let origin = cx.snap.origin.clone();
    let item = |y: f32| Rect::from_min_size(pos2(x0, y), vec2(w, 38.0));

    let nav: Vec<(Nav, Page)> = vec![
        (Nav { glyph: "house", label: "Home", selected: page == Page::Home, badge: String::new(), playing: false }, Page::Home),
        (
            Nav { glyph: "search", label: "Search", selected: matches!(page, Page::Search { .. }), badge: String::new(), playing: false },
            Page::Search { query: String::new() },
        ),
        (
            Nav {
                glyph: "library",
                label: "Library",
                selected: matches!(page, Page::Library { .. }),
                badge: if scanning { "Scanning".into() } else { String::new() },
                playing: false,
            },
            Page::Library { tab: "playlists".into() },
        ),
        (
            Nav {
                glyph: "heart",
                label: "Liked Songs",
                selected: page == Page::List(ListKind::Liked),
                badge: String::new(),
                playing: origin == ListKind::Liked.list_id(),
            },
            Page::List(ListKind::Liked),
        ),
        (
            Nav {
                glyph: "download",
                label: "Downloads",
                selected: page == Page::List(ListKind::Downloads),
                badge: if active > 0 { active.to_string() } else { String::new() },
                playing: origin == ListKind::Downloads.list_id(),
            },
            Page::List(ListKind::Downloads),
        ),
    ];
    for (n, target) in nav {
        any_bars |= n.playing;
        if nav_item(ui, cx, item(y), n, running, lv) {
            cx.ui.push(UiAction::Navigate(target));
        }
        y += 38.0 + 2.0;
    }

    y += 18.0;
    let row = Rect::from_min_size(pos2(x0 + 12.0, y), vec2(w - 12.0, 32.0));
    let plus = Rect::from_min_size(pos2(row.right() - 32.0, y), vec2(32.0, 32.0));
    let file = Rect::from_min_size(pos2(plus.left() - 30.0, y + 1.0), vec2(30.0, 30.0));
    let g = lay(ui, "Playlists", theme::font_semibold(TEXT_SM), th.ink_muted, file.left() - row.left(), 0.0);
    ui.painter().galley(pos2(row.left(), row.center().y - g.size().y * 0.5), g, th.ink_muted);
    if at(ui, file, |ui| widgets::icon_button(ui, cx.assets, th, "file-audio", 14.0, None, false, "Import a playlist file", true)).clicked() {
        cx.ui.push(UiAction::ImportPlaylistFile);
    }
    if at(ui, plus, |ui| widgets::icon_button(ui, cx.assets, th, "plus", 16.0, None, false, "New playlist", true)).clicked() {
        cx.ui.push(UiAction::OpenNewPlaylist(vec![]));
    }
    y += 32.0 + 2.0;

    let settings = Rect::from_min_size(pos2(x0, full.bottom() - 10.0 - 38.0), vec2(w, 38.0));
    let list = Rect::from_min_max(pos2(x0, y), pos2(x0 + w, (settings.top() - 8.0).max(y)));

    let items = entries(cx);
    if items.is_empty() {
        let mut job = LayoutJob::single_section(
            "Playlists can mix Spotify, YouTube, SoundCloud and your own files.".to_owned(),
            TextFormat { font_id: theme::font_regular(TEXT_SM), color: th.ink_muted, ..Default::default() },
        );
        job.wrap.max_width = (list.width() - 24.0).max(0.0);
        job.halign = Align::Center;
        let g = ui.painter().layout_job(job);
        let pos = pos2(list.center().x - g.rect.center().x, list.center().y - g.size().y * 0.5);
        ui.painter().galley(pos, g, th.ink_muted);
    }
    at(ui, list, |ui| {
        egui::ScrollArea::vertical().id_salt("sidebar-playlists").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let mut prev = 0u8;
            for e in items.iter() {
                if e.group != prev {
                    prev = e.group;
                    if e.group > 0 {
                        let (hr, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
                        let text = if e.group == 2 { "From YT Music" } else { "From Spotify" };
                        let g = lay(ui, text, theme::font_semibold(TEXT_SM), th.ink_muted, hr.width() - 12.0, 0.0);
                        ui.painter().galley(pos2(hr.left() + 12.0, hr.top() + 26.0 - g.size().y), g, th.ink_muted);
                    }
                }
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::hover());
                // automatic ids shift when the playing row scrolls away
                let resp = ui.interact(r, ui.scope_id().with(e.kind.list_id()), Sense::click());
                if resp.hovered() {
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                }
                let selected = match (&page, &e.kind) {
                    (Page::List(ListKind::Playlist { id: a }), ListKind::Playlist { id: b }) => a == b,
                    (Page::List(ListKind::Spotify { uri: a, .. } | ListKind::YouTube { uri: a, .. }), ListKind::Spotify { uri: b, .. } | ListKind::YouTube { uri: b, .. }) => a == b,
                    _ => false,
                };
                let playing = origin == e.kind.list_id();
                if ui.is_rect_visible(r) {
                    let bg = if selected {
                        th.surface3
                    } else if resp.hovered() {
                        theme::alpha(th.surface3, 0.5)
                    } else {
                        Color32::TRANSPARENT
                    };
                    ui.painter().rect_filled(r, th.corner_radius_large(), bg);
                    let cy = r.center().y;
                    widgets::draw_mosaic(ui, cx.assets, th, Rect::from_min_size(pos2(r.left() + 6.0, cy - 20.0), vec2(40.0, 40.0)), &e.covers, "list-music", th.radius_large);
                    let mut right = r.right() - 8.0;
                    if e.pinned {
                        widgets::draw_icon(ui, cx.assets, Rect::from_center_size(pos2(right - 6.5, cy), vec2(13.0, 13.0)), "pin", th.ink_muted);
                        right -= 13.0 + 10.0;
                    }
                    if playing {
                        let br = Rect::from_min_size(pos2(right - 13.0, cy - 6.0), vec2(13.0, 12.0));
                        at(ui, br, |ui| widgets::playing_bars(ui, th, running, lv));
                        right -= 13.0 + 10.0;
                    }
                    let x = r.left() + 6.0 + 40.0 + 10.0;
                    let name_color = if selected || playing { th.primary } else { th.ink };
                    let gn = lay(ui, &e.name, theme::font_medium(TEXT), name_color, right - x, 0.0);
                    let gs = lay(ui, &e.subtitle, theme::font_regular(TEXT_XS), th.ink_muted, right - x, 0.0);
                    let top = cy - (gn.size().y + 2.0 + gs.size().y) * 0.5;
                    let sy = top + gn.size().y + 2.0;
                    ui.painter().galley(pos2(x, top), gn, name_color);
                    ui.painter().galley(pos2(x, sy), gs, th.ink_muted);
                }
                widgets::focus_ring(ui, th, &resp, th.corner_radius_large());
                if playing && ui.is_rect_visible(r) {
                    any_bars = true;
                }
                if resp.secondary_clicked() {
                    let pos = resp.interact_pointer_pos().unwrap_or(r.center());
                    cx.ui.push(UiAction::OpenPlaylistMenu { target: e.target.clone(), pos });
                } else if resp.clicked() {
                    cx.ui.push(UiAction::Navigate(Page::List(e.kind.clone())));
                }
                ui.add_space(2.0);
            }
        });
    });

    let n = Nav { glyph: "settings", label: "Settings", selected: page == Page::Settings, badge: String::new(), playing: false };
    if nav_item(ui, cx, settings, n, running, lv) {
        cx.ui.push(UiAction::Navigate(Page::Settings));
    }

    cx.core.visualizer.hold("sidebar-playing-bars", any_bars && live);
    if any_bars && live {
        ui.ctx().request_repaint();
    }
}
