use crate::app::Ctx;
use crate::state::UiAction;
use crate::theme::{self, Theme, TEXT, TEXT_LG, TEXT_SM, TEXT_TITLE, TEXT_XS};
use crate::widgets::{
    brand_button, draw_cover, draw_icon, icon_button, search_field, seek_slider, segmented, settings_card, toggle_row,
};
use eframe::egui::{
    self, pos2, vec2, Align, Align2, Color32, Event, FontId, Key, Label, Layout, Margin, Rect, RichText, ScrollArea, Sense, Stroke,
    StrokeKind, TextEdit, Ui, UiBuilder,
};
use orang_core::hub::AppCore;
use orang_core::settings::AppSettings;

fn upd(core: &AppCore, f: impl FnOnce(&mut AppSettings)) {
    let mut s = core.settings.lock().unwrap();
    f(&mut s);
    s.save();
}

fn txt(ui: &mut Ui, s: &str, font: FontId, color: Color32) {
    ui.add(Label::new(RichText::new(s).font(font).color(color)).selectable(false));
}

fn elide(ui: &Ui, s: &str, font: &FontId, w: f32, middle: bool) -> String {
    let width = |t: &str| ui.painter().layout_no_wrap(t.to_owned(), font.clone(), Color32::WHITE).size().x;
    if width(s) <= w {
        return s.to_owned();
    }
    let chars: Vec<char> = s.chars().collect();
    let build = |keep: usize| -> String {
        if middle {
            let head: String = chars[..keep.div_ceil(2)].iter().collect();
            let tail: String = chars[chars.len() - keep / 2..].iter().collect();
            format!("{head}...{tail}")
        } else {
            let head: String = chars[..keep].iter().collect();
            format!("{head}...")
        }
    };
    let (mut lo, mut hi) = (0usize, chars.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if width(&build(mid)) <= w {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    build(lo)
}

pub fn paint_elided(ui: &Ui, rect: Rect, s: &str, font: FontId, color: Color32, middle: bool) {
    let t = elide(ui, s, &font, rect.width(), middle);
    ui.painter().text(pos2(rect.left(), rect.center().y), Align2::LEFT_CENTER, t, font, color);
}

/// returns the space left over
pub fn row_trailing(ui: &mut Ui, height: f32, spacing: f32, add_right: impl FnOnce(&mut Ui)) -> Rect {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let mut child = ui.new_child(UiBuilder::new().max_rect(rect).layout(Layout::right_to_left(Align::Center)));
    child.spacing_mut().item_spacing.x = spacing;
    add_right(&mut child);
    let used = child.min_rect();
    let right = if used.width() > 0.5 { used.left() - spacing } else { rect.right() };
    Rect::from_min_max(rect.min, pos2(right.max(rect.left()), rect.max.y))
}

fn in_rect(ui: &mut Ui, rect: Rect, spacing: f32, add: impl FnOnce(&mut Ui)) {
    let mut child = ui.new_child(UiBuilder::new().max_rect(rect).layout(Layout::left_to_right(Align::Center)));
    child.spacing_mut().item_spacing.x = spacing;
    add(&mut child);
}

fn seg_width(ui: &Ui, options: &[&str]) -> f32 {
    let mut w = 8.0 + 2.0 * (options.len() as f32 - 1.0);
    for o in options {
        let g = ui.painter().layout_no_wrap((*o).to_owned(), theme::font_bold(TEXT), Color32::WHITE);
        w += (g.size().x + 24.0).max(56.0);
    }
    w
}

fn info_row(ui: &mut Ui, theme: &Theme, title: &str, hint: &str, gap: f32, right_w: f32, right: impl FnOnce(&mut Ui)) {
    let avail = ui.available_width();
    let text_w = (avail - right_w - gap).max(40.0);
    let t = ui.painter().layout(title.to_owned(), theme::font_regular(TEXT), theme.ink, text_w);
    let h = ui.painter().layout(hint.to_owned(), theme::font_regular(TEXT_SM), theme.ink_muted, text_w);
    let text_h = t.size().y + 2.0 + h.size().y;
    let row_h = text_h.max(34.0);
    let (rect, _) = ui.allocate_exact_size(vec2(avail, row_h), Sense::hover());
    let top = rect.center().y - text_h * 0.5;
    ui.painter().galley(pos2(rect.left(), top), t.clone(), theme.ink);
    ui.painter().galley(pos2(rect.left(), top + t.size().y + 2.0), h, theme.ink_muted);
    let r = Rect::from_min_size(pos2(rect.right() - right_w, rect.top()), vec2(right_w, row_h));
    in_rect(ui, r, 5.0, right);
}

fn fixed_text(ui: &mut Ui, w: f32, s: &str, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(w, 16.0), Sense::hover());
    ui.painter().text(rect.left_center(), Align2::LEFT_CENTER, s, theme::font_regular(TEXT_SM), color);
}

fn grid_cols(w: f32) -> usize {
    ((w / 190.0).floor() as usize).max(2)
}

fn avatar(cx: &mut Ctx, ui: &mut Ui, rect: Rect, logged_in: bool, image: &str, letter: &str, color: Color32) {
    let theme = cx.theme;
    let bg = if logged_in { theme::alpha(color, 0.15) } else { theme.surface3 };
    ui.painter().circle_filled(rect.center(), 18.0, bg);
    if logged_in && !image.is_empty() {
        draw_cover(ui, cx.assets, theme, rect, image, "music", 18.0);
    } else {
        let c = if logged_in { color } else { theme.ink_muted };
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, letter, theme::font_bold(TEXT_LG), c);
    }
}

pub fn show(ui: &mut Ui, cx: &mut Ctx) {
    ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        let col_w = (ui.available_width() - 64.0).min(860.0).max(100.0);
        ui.add_space(52.0);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.add_space(32.0);
            ui.vertical(|ui| {
                ui.set_width(col_w);
                ui.spacing_mut().item_spacing.y = 20.0;
                txt(ui, "Settings", theme::font_bold(TEXT_TITLE), cx.theme.ink);
                appearance(ui, cx);
                skins(ui, cx);
                spotify(ui, cx);
                youtube(ui, cx);
                library(ui, cx);
                downloads(ui, cx);
                playback(ui, cx);
                equalizer(ui, cx);
                together(ui, cx);
                discord(ui, cx);
                #[cfg(target_os = "linux")]
                crate::linux::card::show(ui, cx);
                settings_card(ui, cx.theme, "About", "", None, |ui| {
                    let text = format!(
                        "OrangPlayer {} by OrangLT. Playback by mpv, streams by yt-dlp, lyrics by LRCLIB. Inter font and Lucide icons.",
                        env!("CARGO_PKG_VERSION")
                    );
                    txt(ui, &text, theme::font_regular(TEXT_SM), cx.theme.ink_secondary);
                });
            });
        });
        ui.add_space(36.0);
    });
}

fn appearance(ui: &mut Ui, cx: &mut Ctx) {
    let theme = cx.theme;
    let core = cx.core;
    settings_card(ui, theme, "Appearance", "Colors come from the other Orang apps.", None, |ui| {
        let current = core.settings.lock().unwrap().preset.clone();
        let cols = grid_cols(ui.available_width());
        let cell_w = (ui.available_width() - 12.0 * (cols as f32 - 1.0)) / cols as f32;
        for chunk in theme::PRESET_IDS.chunks(cols) {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                for id in chunk {
                    let p = Theme::from_preset(id);
                    let selected = current == *id;
                    let (rect, resp) = ui.allocate_exact_size(vec2(cell_w, 92.0), Sense::click());
                    if resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if resp.clicked() {
                        upd(core, |s| s.preset = id.to_string());
                    }
                    let (bw, bc) = if selected { (2.0, theme.primary) } else { (1.0, theme.border) };
                    ui.painter().rect(rect, theme.corner_radius_large(), p.surface1, Stroke::new(bw, bc), StrokeKind::Inside);
                    crate::widgets::focus_ring(ui, theme, &resp.clone().with_new_rect(rect.expand(4.0)), theme.corner_radius_large());
                    let sw_r = if p.radius > 0.0 { 5 } else { 0 };
                    for (i, c) in [p.surface0, p.surface2, p.surface4, p.primary].into_iter().enumerate() {
                        let r = Rect::from_min_size(rect.min + vec2(12.0 + i as f32 * 26.0, 12.0), vec2(22.0, 22.0));
                        ui.painter().rect(r, egui::CornerRadius::same(sw_r), c, Stroke::new(1.0, p.border), StrokeKind::Inside);
                    }
                    let g1 = ui.painter().layout_no_wrap(p.name.to_owned(), theme::font_semibold(TEXT), p.ink);
                    let g2 = ui.painter().layout_no_wrap(format!("from {}", p.from), theme::font_regular(TEXT_XS), p.ink_muted);
                    let top = rect.bottom() - 10.0 - g1.size().y - g2.size().y;
                    let h1 = g1.size().y;
                    ui.painter().galley(pos2(rect.left() + 12.0, top), g1, p.ink);
                    ui.painter().galley(pos2(rect.left() + 12.0, top + h1), g2, p.ink_muted);
                }
            });
        }
        let (snow, heavy, reduce) = {
            let s = core.settings.lock().unwrap();
            (s.snow, s.heavy_snow, s.reduce_motion)
        };
        if theme.has_snow {
            let mut v = snow;
            if toggle_row(ui, theme, "Snowfall", "Snow falls over the window and piles up on the player bar.", &mut v, true) {
                upd(core, |s| s.snow = v);
            }
        }
        if theme.snowing() {
            let mut v = heavy;
            if toggle_row(ui, theme, "Heavy snow", "", &mut v, true) {
                upd(core, |s| s.heavy_snow = v);
            }
        }
        let mut v = reduce;
        if toggle_row(ui, theme, "Reduce motion", "Turns off hover lifts and slides.", &mut v, true) {
            upd(core, |s| s.reduce_motion = v);
        }
    });
}

fn skins(ui: &mut Ui, cx: &mut Ctx) {
    let theme = cx.theme;
    let core = cx.core;
    let all = core.skins.skins();
    let current = core.settings.lock().unwrap().skin.clone();
    let expanded = cx.ui.settings_skins_expanded;
    let shown: Vec<_> = all.iter().filter(|s| expanded || s.builtin || s.id == current).collect();
    let hidden = all.len() - shown.len();
    let sub = "A skin swaps the whole window for a different player. Windows Media Player skins work too, you can download them here. Drop a .wmz into the skins folder and it shows up here.";
    settings_card(ui, theme, "Skins", sub, Some(("here", "https://wmpskinsarchive.neocities.org/")), |ui| {
        let cols = grid_cols(ui.available_width());
        let cell_w = (ui.available_width() - 12.0 * (cols as f32 - 1.0)) / cols as f32;
        for chunk in shown.chunks(cols) {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                for s in chunk {
                    let selected = current == s.id;
                    let (rect, resp) = ui.allocate_exact_size(vec2(cell_w, 92.0), Sense::click());
                    if resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if resp.clicked() {
                        cx.ui.push(UiAction::RequestSkin(s.id.clone()));
                    }
                    let fill = if resp.hovered() { theme.surface3 } else { theme.surface2 };
                    let (bw, bc) = if selected { (2.0, theme.primary) } else { (1.0, theme.border) };
                    ui.painter().rect(rect, theme.corner_radius_large(), fill, Stroke::new(bw, bc), StrokeKind::Inside);
                    crate::widgets::focus_ring(ui, theme, &resp.clone().with_new_rect(rect.expand(4.0)), theme.corner_radius_large());
                    let inner = rect.shrink(12.0);
                    let icon = if s.id == "mini" { "picture-in-picture-2" } else { "palette" };
                    let ic = if selected { theme.primary } else { theme.ink_secondary };
                    let name_w = inner.width() - 15.0 - 6.0;
                    let name = elide(ui, &s.name, &theme::font_semibold(TEXT), name_w, false);
                    let ng = ui.painter().layout_no_wrap(name, theme::font_semibold(TEXT), theme.ink);
                    let row_h = ng.size().y.max(15.0);
                    draw_icon(ui, cx.assets, Rect::from_center_size(pos2(inner.left() + 7.5, inner.top() + row_h * 0.5), vec2(15.0, 15.0)), icon, ic);
                    ui.painter().galley(pos2(inner.left() + 21.0, inner.top() + (row_h - ng.size().y) * 0.5), ng, theme.ink);
                    let foot = match (s.builtin, s.author.is_empty()) {
                        (true, _) => "Built in".to_string(),
                        (false, true) => "Your skins folder".to_string(),
                        (false, false) => format!("Your skins folder, by {}", s.author),
                    };
                    let ff = theme::font_regular(10.0);
                    let fg = ui.painter().layout_no_wrap(elide(ui, &foot, &ff, inner.width(), false), ff, theme.ink_muted);
                    ui.painter().galley(pos2(inner.left(), inner.bottom() - fg.size().y), fg.clone(), theme.ink_muted);
                    let dtop = inner.top() + row_h + 2.0;
                    let dh = inner.bottom() - fg.size().y - 2.0 - dtop;
                    let df = theme::font_regular(TEXT_XS);
                    let line_h = ui.painter().layout_no_wrap("A".into(), df.clone(), theme.ink_muted).size().y;
                    let rows = ((dh / line_h).floor() as usize).max(1);
                    if dh >= line_h && !s.description.is_empty() {
                        let mut job = egui::text::LayoutJob::simple(s.description.clone(), df, theme.ink_muted, inner.width() + 2.0);
                        job.wrap.max_rows = rows;
                        job.wrap.overflow_character = Some('…');
                        let g = ui.painter().layout_job(job);
                        ui.painter().galley(pos2(inner.left(), dtop), g, theme.ink_muted);
                    }
                    if s.name.chars().count() > 20 {
                        resp.on_hover_text(s.name.clone());
                    }
                }
            });
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            if expanded || hidden > 0 {
                let text = if expanded {
                    "Show fewer".to_string()
                } else {
                    format!("Show {}", orang_core::tracks::plural(hidden, "more skin", "more skins"))
                };
                let glyph = if expanded { "chevron-down" } else { "chevron-right" };
                if brand_button(ui, cx.assets, theme, &text, Some(glyph), true, true).clicked() {
                    cx.ui.settings_skins_expanded = !expanded;
                }
            }
            if brand_button(ui, cx.assets, theme, "Open skins folder", Some("folder"), true, true).clicked() {
                cx.ui.push(UiAction::OpenPath(core.skins.user_dir().to_string_lossy().to_string()));
            }
            if brand_button(ui, cx.assets, theme, "Rescan", Some("refresh-cw"), true, true).clicked() {
                core.skins.rescan();
            }
        });
    });
}

fn spotify(ui: &mut Ui, cx: &mut Ctx) {
    let theme = cx.theme;
    let core = cx.core;
    let s = core.spotify.snapshot();
    let color = theme::source_badge_info("spotify", theme).1;
    let sub = if !s.available {
        "The orang-spotify helper isn't installed, so Spotify links play their YouTube match."
    } else if s.logged_in {
        "Your playlists and liked songs show up in the sidebar and Liked Songs."
    } else {
        "Log in with your Spotify account in the browser. Nothing to register."
    };
    settings_card(ui, theme, "Spotify", sub, None, |ui| {
        if s.available {
            let left = row_trailing(ui, 40.0, 12.0, |ui| {
                if s.logged_in {
                    if brand_button(ui, cx.assets, theme, "Log out", Some("log-out"), true, true).clicked() {
                        core.spotify.logout();
                    }
                    if icon_button(ui, cx.assets, theme, "refresh-cw", 18.0, None, false, "Reload playlists and likes", true).clicked() {
                        core.spotify.refresh();
                    }
                } else {
                    let text = if s.busy { "Waiting for the browser" } else { "Log in" };
                    if brand_button(ui, cx.assets, theme, text, Some("log-in"), false, !s.busy).clicked() {
                        core.spotify.login();
                    }
                }
            });
            let av = Rect::from_min_size(pos2(left.left(), left.center().y - 18.0), vec2(36.0, 36.0));
            let user = if s.logged_in && !s.name.is_empty() { s.name.clone() } else { "You".to_string() };
            let letter = if s.logged_in { user.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default() } else { "?".into() };
            avatar(cx, ui, av, s.logged_in, &s.image, &letter, color);
            let sub2 = if !s.logged_in {
                ""
            } else if s.premium {
                "Premium, plays in the app"
            } else {
                "Free, plays the YouTube match"
            };
            let tx = av.right() + 12.0;
            let w = (left.right() - tx).max(10.0);
            let name = if s.logged_in { s.name.as_str() } else { "Not logged in" };
            let ng = ui.painter().layout(name.to_owned(), theme::font_semibold(TEXT), theme.ink, w);
            let sg = (!sub2.is_empty()).then(|| ui.painter().layout(sub2.to_owned(), theme::font_regular(TEXT_XS), theme.ink_muted, w));
            let th = ng.size().y + sg.as_ref().map_or(0.0, |g| 1.0 + g.size().y);
            let top = left.center().y - th * 0.5;
            let nh = ng.size().y;
            ui.painter().galley(pos2(tx, top), ng, theme.ink);
            if let Some(g) = sg {
                ui.painter().galley(pos2(tx, top + nh + 1.0), g, theme.ink_muted);
            }
        }
        if s.logged_in {
            let hint = if s.search_enabled {
                "On. Search looks through all of Spotify."
            } else {
                "Off, search only looks through your Spotify library. Turning it on asks for a second login that shows up as \"ncspot\", the client Spotify allows to search."
            };
            let mut v = s.search_enabled;
            if toggle_row(ui, theme, "Search the Spotify catalog", hint, &mut v, !s.busy) {
                if v {
                    core.spotify.search_login();
                } else {
                    core.spotify.search_logout();
                }
            }
        }
    });
}

fn youtube(ui: &mut Ui, cx: &mut Ctx) {
    let theme = cx.theme;
    let core = cx.core;
    let y = core.youtube.snapshot();
    let color = theme::source_badge_info("ytmusic", theme).1;
    let sub = if !y.available {
        "OrangPlayer is missing its YouTube Music part. Reinstall OrangPlayer."
    } else if y.logged_in {
        "Your playlists show up in the sidebar, and likes sync both ways with Liked Songs."
    } else {
        "Uses the YouTube Music login in your browser to bring in your playlists and liked songs. Sign in there first."
    };
    settings_card(ui, theme, "YouTube Music", sub, None, |ui| {
        if !y.available {
            return;
        }
        let broken = !y.problem.is_empty();
        let left = row_trailing(ui, 40.0, 12.0, |ui| {
            if y.logged_in {
                if brand_button(ui, cx.assets, theme, "Disconnect", Some("log-out"), true, true).clicked() {
                    core.youtube.logout();
                }
                if icon_button(ui, cx.assets, theme, "refresh-cw", 18.0, None, false, "Reload playlists and likes", true).clicked() {
                    core.youtube.refresh();
                }
            }
            if !y.logged_in || broken {
                let text = if y.busy { "Connecting" } else if y.logged_in { "Connect again" } else { "Connect" };
                if brand_button(ui, cx.assets, theme, text, Some("log-in"), false, !y.busy).clicked() {
                    core.youtube.login();
                }
            }
        });
        let av = Rect::from_min_size(pos2(left.left(), left.center().y - 18.0), vec2(36.0, 36.0));
        let letter = if y.logged_in && !y.name.is_empty() {
            y.name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default()
        } else {
            "?".into()
        };
        avatar(cx, ui, av, y.logged_in, &y.image, &letter, color);
        let name = if y.logged_in { if y.name.is_empty() { "Connected" } else { y.name.as_str() } } else { "Not connected" };
        let r = Rect::from_min_max(pos2(av.right() + 12.0, left.top()), left.right_bottom());
        paint_elided(ui, r, name, theme::font_semibold(TEXT), theme.ink, false);
        if broken {
            ui.add(Label::new(RichText::new(&y.problem).font(theme::font_regular(TEXT)).color(theme.danger)).wrap());
        }
        if y.logged_in && !broken {
            cx.ui.ytmusic_paste_open = false;
            cx.ui.ytmusic_paste.clear();
            return;
        }
        let open = cx.ui.ytmusic_paste_open;
        if brand_button(ui, cx.assets, theme, "Paste login", Some(if open { "chevron-down" } else { "chevron-right" }), true, true).clicked() {
            cx.ui.ytmusic_paste_open = !open;
        }
        if open {
            paste_login(ui, cx, y.busy);
        }
    });
}

// for browsers that keep their login to themselves
fn paste_login(ui: &mut Ui, cx: &mut Ctx, busy: bool) {
    let theme = cx.theme;
    for step in [
        "1. Open music.youtube.com in a private browser window and sign in.",
        "2. Press F12, pick Network, then click Library on the page.",
        "3. Right click a line that starts with browse, pick Copy, then Copy as cURL.",
        "4. Paste it here. Close the private window, but don't sign out.",
    ] {
        ui.add(Label::new(RichText::new(step).font(theme::font_regular(TEXT)).color(theme.ink)).wrap());
    }
    let w = ui.available_width();
    // it opens the whole account, so hide it like a password
    let edit = TextEdit::singleline(&mut cx.ui.ytmusic_paste)
        .password(true)
        .hint_text("Copied request")
        .font(theme::font_regular(TEXT))
        .margin(Margin::symmetric(12, 9))
        .desired_width(w - 24.0);
    let field = ui.add(edit);
    // the field turns line breaks into spaces, the headers need them
    if field.has_focus()
        && let Some(raw) = ui.input(|i| i.events.iter().find_map(|e| if let Event::Paste(t) = e { Some(t.clone()) } else { None }))
    {
        cx.ui.ytmusic_paste = raw;
    }
    let enter = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
    let clicked = brand_button(ui, cx.assets, theme, "Connect with this login", None, false, !busy).clicked();
    if (enter || clicked) && !busy {
        let copied = std::mem::take(&mut cx.ui.ytmusic_paste);
        cx.core.youtube.login_pasted(&copied);
    }
}

fn library(ui: &mut Ui, cx: &mut Ctx) {
    let theme = cx.theme;
    let core = cx.core;
    settings_card(ui, theme, "Library", "Folders are scanned for audio and video, and watched for new files.", None, |ui| {
        for folder in core.library.folders() {
            let left = row_trailing(ui, 31.0, 5.0, |ui| {
                if icon_button(ui, cx.assets, theme, "x", 15.0, None, false, "Remove folder", true).clicked() {
                    core.library.remove_folder(&folder);
                }
            });
            draw_icon(ui, cx.assets, Rect::from_center_size(pos2(left.left() + 9.0, left.center().y), vec2(18.0, 18.0)), "folder", theme.ink_secondary);
            let r = Rect::from_min_max(pos2(left.left() + 23.0, left.top()), left.right_bottom());
            paint_elided(ui, r, &folder, theme::font_regular(TEXT), theme.ink, true);
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            if brand_button(ui, cx.assets, theme, "Add folder", Some("folder"), true, true).clicked() {
                cx.ui.push(UiAction::PickFolder);
            }
            let scanning = core.library.scanning();
            let text = if scanning { "Scanning" } else { "Rescan" };
            if brand_button(ui, cx.assets, theme, text, Some("refresh-cw"), true, !scanning).clicked() {
                core.library.rescan();
            }
        });
    });
}

pub fn download_formats(ui: &mut Ui, cx: &mut Ctx) {
    let theme = cx.theme;
    let core = cx.core;
    let rows: [(&str, &[&str], &[(&str, &str)], String, bool); 2] = [
        (
            "Audio format",
            &["MP3", "FLAC", "M4A", "WAV"],
            &[
                ("mp3", "Plays on anything. Highest quality VBR."),
                ("flac", "Lossless, bigger files. YouTube audio is already compressed, so it won't sound better than the source."),
                ("m4a", "Keeps YouTube's own AAC stream when there is one, so no re-encoding."),
                ("wav", "Uncompressed. Much bigger files, same quality as the source."),
            ],
            core.downloads.audio_format(),
            true,
        ),
        (
            "Video format",
            &["MP4", "MKV"],
            &[
                ("mp4", "Plays on anything. Picks H.264 video with AAC sound, up to 1080p."),
                ("mkv", "Best quality streams as they come, up to 1080p. Some phones and TVs won't play it."),
            ],
            core.downloads.video_format(),
            false,
        ),
    ];
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 12.0;
        for (label, options, hints, value, audio) in rows {
            let hint = hints.iter().find(|h| h.0 == value).map_or("", |h| h.1);
            let w = seg_width(ui, options);
            info_row(ui, theme, label, hint, 12.0, w, |ui| {
                if let Some(v) = segmented(ui, theme, options, &value.to_uppercase()).map(|v| v.to_lowercase()) {
                    if audio {
                        core.set_audio_format(&v);
                    } else {
                        core.set_video_format(&v);
                    }
                }
            });
        }
    });
}

fn downloads(ui: &mut Ui, cx: &mut Ctx) {
    let theme = cx.theme;
    let core = cx.core;
    let sub = "Offline copies play first, so downloaded songs work without a connection. Spotify songs download their YouTube match.";
    settings_card(ui, theme, "Downloads", sub, None, |ui| {
        let folder = core.downloads.folder();
        let left = row_trailing(ui, 40.0, 5.0, |ui| {
            if brand_button(ui, cx.assets, theme, "Change", None, true, true).clicked() {
                cx.ui.push(UiAction::PickDownloadFolder);
            }
            if brand_button(ui, cx.assets, theme, "Open", Some("folder"), true, true).clicked() {
                cx.ui.push(UiAction::OpenPath(folder.clone()));
            }
        });
        draw_icon(ui, cx.assets, Rect::from_center_size(pos2(left.left() + 9.0, left.center().y), vec2(18.0, 18.0)), "hard-drive", theme.ink_secondary);
        let r = Rect::from_min_max(pos2(left.left() + 23.0, left.top()), left.right_bottom());
        paint_elided(ui, r, &folder, theme::font_regular(TEXT), theme.ink, true);
        download_formats(ui, cx);
        let mut v = core.downloads.auto_liked();
        if toggle_row(ui, theme, "Download liked songs", "Every song you like is saved for offline listening.", &mut v, true) {
            core.set_auto_liked(v);
        }
    });
}

fn playback(ui: &mut Ui, cx: &mut Ctx) {
    let theme = cx.theme;
    let core = cx.core;
    let p = &core.player;
    settings_card(ui, theme, "Playback", "", None, |ui| {
        let mut v = p.audio_only();
        if toggle_row(ui, theme, "Audio only for YouTube", "Streams just the sound. Switch any time with the video button in the player, playback keeps its place.", &mut v, true) {
            p.set_audio_only(v);
        }
        let (vis, bar_vis) = {
            let s = core.settings.lock().unwrap();
            (s.visualizer, s.bar_visualizer)
        };
        let mut v = vis;
        if toggle_row(ui, theme, "Visualizer", "Spectrum bars on Now Playing and in fullscreen lyrics.", &mut v, true) {
            upd(core, |s| s.visualizer = v);
        }
        let mut v = bar_vis;
        if toggle_row(ui, theme, "Visualizer behind the player bar", "Faint spectrum bars behind the controls at the bottom.", &mut v, true) {
            upd(core, |s| s.bar_visualizer = v);
        }
        let mut v = p.trim_silence();
        if toggle_row(ui, theme, "Skip silence at the start and end", "Quiet lead-ins and long silent endings fly past. Pauses in the middle of a song stay.", &mut v, true) {
            p.set_trim_silence(v);
        }

        let cf = p.crossfade();
        info_row(ui, theme, "Crossfade", "Blends the end of one song into the next. Off means gapless: albums flow straight through.", 5.0, 220.0 + 5.0 + 48.0, |ui| {
            let mut val = cf;
            let r = ui.allocate_ui(vec2(220.0, 20.0), |ui| seek_slider(ui, theme, &mut val, 0.0..=12.0, None, true, false, Some(1.0), "Crossfade in seconds")).inner;
            if r.changed {
                p.set_crossfade(val);
            }
            let t = if cf > 0.0 { format!("{} s", cf) } else { "Off".to_string() };
            fixed_text(ui, 48.0, &t, theme.ink_secondary);
        });

        let sp = p.speed();
        let hint = if core.song_has_speed() {
            "This song has its own speed, changes here only apply to it."
        } else {
            "For every song. To give one song its own speed, pick \"Keep for this song\" from the speed button."
        };
        info_row(ui, theme, "Speed", hint, 5.0, 220.0 + 5.0 + 48.0, |ui| {
            let mut val = sp;
            let r = ui.allocate_ui(vec2(220.0, 20.0), |ui| seek_slider(ui, theme, &mut val, 0.5..=2.0, None, true, false, Some(0.05), "Playback speed")).inner;
            if r.changed {
                p.set_speed(val);
            }
            fixed_text(ui, 48.0, &format!("{:.2}x", sp), theme.ink_secondary);
        });

        let radio = core.settings.lock().unwrap().radio.clone();
        let hint = match radio.as_str() {
            "spotify" => "Spotify radio of the last few Spotify songs. Needs your Spotify login, and only follows Spotify songs.",
            "off" => "Playback stops after the last song.",
            _ => "YT Music's radio of the last song, from any source. No login needed.",
        };
        let names = [("ytmusic", "YT Music"), ("spotify", "Spotify"), ("off", "Off")];
        let labels = ["YT Music", "Spotify", "Off"];
        let cur = names.iter().find(|n| n.0 == radio).map_or("", |n| n.1);
        let w = seg_width(ui, &labels);
        info_row(ui, theme, "Radio when the queue ends", hint, 5.0, w, |ui| {
            if let Some(v) = segmented(ui, theme, &labels, cur) {
                if let Some(n) = names.iter().find(|n| n.1 == v) {
                    core.set_radio(n.0);
                }
            }
        });

        let mut v = p.sponsor_block();
        if toggle_row(ui, theme, "Skip with SponsorBlock", "Skips sponsor, intro, outro and off-topic parts of YouTube videos. Ads never play either way: streams come through yt-dlp and never load youtube.com.", &mut v, true) {
            p.set_sponsor_block(v);
        }
    });
}

fn equalizer(ui: &mut Ui, cx: &mut Ctx) {
    let theme = cx.theme;
    let core = cx.core;
    const BANDS: [&str; 10] = ["31", "62", "125", "250", "500", "1k", "2k", "4k", "8k", "16k"];
    const PRESETS: [(&str, [f64; 10]); 5] = [
        ("Flat", [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
        ("Bass", [6.0, 5.0, 4.0, 2.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
        ("Vocal", [-2.0, -2.0, -1.0, 1.0, 3.0, 4.0, 3.0, 1.0, 0.0, -1.0]),
        ("Treble", [0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 2.0, 4.0, 5.0, 6.0]),
        ("Loud", [5.0, 4.0, 1.0, 0.0, -1.0, -1.0, 0.0, 2.0, 4.0, 5.0]),
    ];
    let sub = "Shapes the sound of everything that plays, Spotify included. Windows Media Player skins with their own equalizer take over while they're on.";
    settings_card(ui, theme, "Equalizer", sub, None, |ui| {
        let gains = core.settings.lock().unwrap().eq;
        let cur = PRESETS.iter().find(|p| p.1 == gains).map_or("", |p| p.0);
        let names: Vec<&str> = PRESETS.iter().map(|p| p.0).collect();
        if let Some(v) = segmented(ui, theme, &names, cur) {
            if let Some(p) = PRESETS.iter().find(|p| p.0 == v) {
                core.set_eq(p.1);
            }
        }
        let cw = ui.available_width() / 10.0;
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            for i in 0..10 {
                ui.allocate_ui_with_layout(vec2(cw, 10.0), Layout::top_down(Align::Center), |ui| {
                    ui.set_width(cw);
                    ui.spacing_mut().item_spacing.y = 6.0;
                    let g = gains[i];
                    let n = g.round() as i32;
                    let label = format!("{}{}", if g > 0.0 { "+" } else { "" }, n);
                    let c = if g != 0.0 { theme.primary } else { theme.ink_muted };
                    txt(ui, &label, theme::font_regular(TEXT_XS), c);
                    let mut val = g;
                    if seek_slider(ui, theme, &mut val, -12.0..=12.0, None, true, true, Some(0.5), &format!("{} Hz equalizer gain", BANDS[i])).changed {
                        let mut ng = gains;
                        ng[i] = val;
                        core.set_eq(ng);
                    }
                    txt(ui, BANDS[i], theme::font_regular(TEXT_XS), theme.ink_secondary);
                });
            }
        });
    });
}

fn together(ui: &mut Ui, cx: &mut Ctx) {
    let theme = cx.theme;
    let core = cx.core;
    let t = core.together.snapshot();
    let sub = if !t.active {
        "Start a room and send the link to a friend. You hear the same song at the same moment, and both of you can pick, pause, seek and change the speed. Spotify songs play their YouTube match so both sides hear the same file.".to_string()
    } else if t.connecting {
        "Connecting...".to_string()
    } else if t.members > 1 {
        format!(
            "{} {}",
            t.members - 1,
            if t.members == 2 { "other person is listening with you." } else { "other people are listening with you." }
        )
    } else {
        "Waiting for someone to join. Send them the link.".to_string()
    };
    settings_card(ui, theme, "Listen together", &sub, None, |ui| {
        if !t.active {
            let mut code = std::mem::take(&mut cx.ui.settings_room_code);
            let mut join = false;
            let left = row_trailing(ui, 40.0, 8.0, |ui| {
                if brand_button(ui, cx.assets, theme, "Join", Some("log-in"), true, !code.trim().is_empty()).clicked() {
                    join = true;
                }
            });
            in_rect(ui, left, 8.0, |ui| {
                if brand_button(ui, cx.assets, theme, "Start a room", Some("users"), false, true).clicked() {
                    core.together.start();
                }
                let r = search_field(ui, cx.assets, theme, &mut code, "Paste a link or code to join", None, 40.0, TEXT, false);
                if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    join = true;
                }
            });
            if join {
                if core.together.join(&code) {
                    code.clear();
                } else {
                    cx.ui.toast("That isn't a room code", "error");
                }
            }
            cx.ui.settings_room_code = code;
        } else if !t.connecting {
            let left = row_trailing(ui, 40.0, 8.0, |ui| {
                if brand_button(ui, cx.assets, theme, "Leave", Some("log-out"), true, true).clicked() {
                    core.together.leave();
                }
                if icon_button(ui, cx.assets, theme, "copy", 18.0, None, false, "Copy the link to send", true).clicked() {
                    cx.ui.push(UiAction::CopyText(t.link.clone()));
                    cx.ui.toast("Link copied, anyone who opens it can join", "info");
                }
            });
            paint_elided(ui, left, &t.room, FontId::monospace(TEXT), theme.ink, true);
        }
    });
}

fn discord(ui: &mut Ui, cx: &mut Ctx) {
    let theme = cx.theme;
    let core = cx.core;
    settings_card(ui, theme, "Discord", "Shows what you're listening to on your Discord profile.", None, |ui| {
        let enabled = core.discord.enabled();
        let hint = if !enabled {
            ""
        } else if core.discord.connected() {
            "Connected to Discord."
        } else {
            "Waiting for Discord to start."
        };
        let mut v = enabled;
        if toggle_row(ui, theme, "Show what's playing", hint, &mut v, true) {
            core.set_discord_enabled(v);
        }
    });
}
