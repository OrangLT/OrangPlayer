use crate::app::Ctx;
use crate::pages::settings::{download_formats, paint_elided, row_trailing};
use crate::state::{ActiveModal, ConfirmAction, ListKind, NameDialogMode, Page, UiAction};
use crate::theme::{self, Theme, TEXT, TEXT_LG, TEXT_SM, TEXT_XL, TEXT_XS};
use crate::widgets::{brand_button, draw_icon, draw_logo, draw_mosaic, focus_ring, icon_button, search_field, toggle_row};
use eframe::egui::{
    self, pos2, vec2, Align, Color32, Frame, Id, Label, Layout, Margin, Rect, RichText, ScrollArea, Sense, Stroke,
    Ui,
};
use orang_core::tracks::{plural, Track};

fn lbl(ui: &mut Ui, s: &str, font: egui::FontId, color: Color32) {
    ui.add(Label::new(RichText::new(s).font(font).color(color)).selectable(false));
}

fn centered(ui: &mut Ui, s: &str, font: egui::FontId, color: Color32) {
    ui.vertical_centered(|ui| ui.add(Label::new(RichText::new(s).font(font).color(color)).selectable(false).halign(Align::Center)));
}

fn elided_title(ui: &mut Ui, s: &str, theme: &Theme) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 19.0), Sense::hover());
    paint_elided(ui, rect, s, theme::font_bold(TEXT_LG), theme.ink, false);
}

fn popup_frame(theme: &Theme, pad: f32) -> Frame {
    Frame::NONE
        .fill(theme.surface2)
        .stroke(Stroke::new(1.0, theme.border_strong))
        .corner_radius(theme.corner_radius_large())
        .inner_margin(Margin::same((pad - 1.0) as i8))
}

fn modal(ctx: &egui::Context, theme: &Theme, pad: f32, dim: f32, add: impl FnOnce(&mut Ui)) -> egui::ModalResponse<()> {
    let id = Id::unique("orang_modal");
    let (pass, now) = (ctx.cumulative_pass_nr(), ctx.input(|i| i.time));
    // a dialog that wasnt there in the last frame fades in
    let opened = ctx.data(|d| d.get_temp::<(u64, f64)>(id)).filter(|(seen, _)| pass - seen <= 1).map_or(now, |(_, at)| at);
    ctx.data_mut(|d| d.insert_temp(id, (pass, opened)));
    let secs = theme.normal_secs();
    let t = if secs <= 0.0 { 1.0 } else { theme::ease_out_cubic(((now - opened) as f32 / secs).min(1.0)) };
    if t < 1.0 {
        ctx.request_repaint();
    }
    let mut frame = popup_frame(theme, pad);
    frame.fill = frame.fill.gamma_multiply(t);
    frame.stroke.color = frame.stroke.color.gamma_multiply(t);
    let r = egui::Modal::new(id).backdrop_color(Color32::from_black_alpha((dim * t * 255.0).round() as u8)).frame(frame).show(ctx, |ui| {
        ui.multiply_opacity(t);
        add(ui)
    });
    // egui centers with the last size, so a new size needs one more pass
    let size = r.response.rect.size();
    if ctx.data_mut(|d| std::mem::replace(d.get_temp_mut_or(id.with("size"), size), size)) != size {
        ctx.request_discard("dialog size");
        ctx.request_repaint();
    }
    r
}

fn select_all(ctx: &egui::Context, id: Id, len: usize) {
    if let Some(mut st) = egui::TextEdit::load_state(ctx, id) {
        st.cursor.set_char_range(Some(egui::text::CCursorRange::two(
            egui::text::CCursor::new(0),
            egui::text::CCursor::new(len),
        )));
        st.store(ctx, id);
    }
}

pub fn show(ctx: &egui::Context, cx: &mut Ctx) {
    if cx.ui.modal.is_none() {
        let (onboarded, skin) = {
            let s = cx.core.settings.lock().unwrap();
            (s.onboarded, s.skin.clone())
        };
        if !onboarded && skin == "default" {
            cx.ui.modal = Some(ActiveModal::Onboarding { step: 0 });
        } else if let Some(code) = cx.ui.asked_to_join.take() {
            cx.ui.modal = Some(ActiveModal::Confirm {
                title: "Join this room?".into(),
                text: "You hear what the room plays, and everyone in it can pick songs and pause.".into(),
                action: "Join".into(),
                on_confirm: ConfirmAction::JoinRoom { code },
            });
        }
    }
    let Some(m) = cx.ui.modal.take() else { return };
    let kept = match m {
        ActiveModal::Onboarding { step } => onboarding(ctx, cx, step),
        ActiveModal::NameDialog { title, action, text, mode, just_opened } => {
            name_dialog(ctx, cx, title, action, text, mode, just_opened)
        }
        ActiveModal::PlaylistPicker { tracks } => playlist_picker(ctx, cx, tracks),
        m @ ActiveModal::TagEditor { .. } => tag_editor(ctx, cx, m),
        ActiveModal::Confirm { title, text, action, on_confirm } => confirm(ctx, cx, title, text, action, on_confirm),
        ActiveModal::TrustSkin { skin } => trust(ctx, cx, skin),
    };
    // a handler may have opened another modal, that one wins
    if cx.ui.modal.is_none() {
        cx.ui.modal = kept;
    }
}

fn button_row(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        add(ui);
    });
}

fn confirm(ctx: &egui::Context, cx: &mut Ctx, title: String, text: String, action: String, on_confirm: ConfirmAction) -> Option<ActiveModal> {
    let theme = cx.theme;
    let gone = matches!(on_confirm, ConfirmAction::DeleteLocalPlaylist { .. } | ConfirmAction::RemoveSpotifyPlaylist { .. });
    let red = Theme {
        primary: theme.danger,
        primary_hover: theme::lerp_color(theme.danger, theme.ink, 0.12),
        primary_active: theme::lerp_color(theme.danger, Color32::BLACK, 0.12),
        ink_on_primary: if theme.dark { Color32::from_rgb(0x1f, 0x08, 0x06) } else { Color32::WHITE },
        ..theme.clone()
    };
    let mut accept = false;
    let mut cancel = false;
    let r = modal(ctx, theme, 20.0, 0.55, |ui| {
        ui.set_width(380.0);
        ui.spacing_mut().item_spacing.y = 12.0;
        elided_title(ui, &title, theme);
        lbl(ui, &text, theme::font_regular(TEXT_SM), theme.ink_secondary);
        button_row(ui, |ui| {
            if brand_button(ui, cx.assets, if gone { &red } else { theme }, &action, None, false, true).clicked() {
                accept = true;
            }
            if brand_button(ui, cx.assets, theme, "Cancel", None, true, true).clicked() {
                cancel = true;
            }
        });
    });
    if r.should_close() || cancel {
        return None;
    }
    if accept {
        run_confirm(cx, on_confirm);
        return None;
    }
    Some(ActiveModal::Confirm { title, text, action, on_confirm })
}

fn run_confirm(cx: &mut Ctx, a: ConfirmAction) {
    let core = cx.core;
    let on_page = |cx: &Ctx, k: ListKind| matches!(cx.ui.current_page(), Page::List(cur) if *cur == k);
    match a {
        ConfirmAction::JoinRoom { code } => {
            core.together.join(&code);
        }
        ConfirmAction::RemoveSpotifyPlaylist { uri, list_id } => {
            core.spotify.remove_playlist(&uri);
            core.library.set_list_image(&list_id, "");
            core.library.set_order(&list_id, &[]);
            let here = matches!(cx.ui.current_page(), Page::List(ListKind::Spotify { uri: u, .. }) if *u == uri);
            if here {
                cx.ui.navigate(Page::Home);
            }
        }
        ConfirmAction::DeleteLocalPlaylist { id, name } => {
            core.library.delete_playlist(id);
            if on_page(cx, ListKind::Playlist { id }) {
                cx.ui.navigate(Page::Home);
            }
            cx.ui.toast(format!("Deleted {name}"), "info");
        }
        ConfirmAction::ReloadRemotePlaylist { service, uri, list_id } => {
            core.library.set_order(&list_id, &[]);
            cx.ui.list_remote_loading = true;
            if service == "spotify" {
                core.spotify.load_playlist(&uri, true);
            } else {
                core.youtube.load_playlist(&uri);
            }
        }
    }
}

fn trust(ctx: &egui::Context, cx: &mut Ctx, skin: orang_core::skins::SkinInfo) -> Option<ActiveModal> {
    let theme = cx.theme;
    let mut accept = false;
    let mut cancel = false;
    let name = if skin.name.is_empty() { "this skin" } else { skin.name.as_str() };
    let r = modal(ctx, theme, 20.0, 0.55, |ui| {
        ui.set_width(380.0);
        ui.spacing_mut().item_spacing.y = 12.0;
        lbl(ui, &format!("Load {name}?"), theme::font_bold(TEXT_LG), theme.ink);
        let by = if skin.author.is_empty() { String::new() } else { format!(", made by {}", skin.author) };
        let body = format!(
            "Skins are small programs. This one comes from your skins folder{by}. It can do anything the player can, so only load skins from people you trust."
        );
        lbl(ui, &body, theme::font_regular(TEXT_SM), theme.ink_secondary);
        button_row(ui, |ui| {
            if brand_button(ui, cx.assets, theme, "Load skin", None, false, true).clicked() {
                accept = true;
            }
            if brand_button(ui, cx.assets, theme, "Cancel", None, true, true).clicked() {
                cancel = true;
            }
        });
    });
    if r.should_close() || cancel {
        return None;
    }
    if accept {
        cx.core.trust_skin(&skin.id);
        cx.ui.push(UiAction::RequestSkin(skin.id));
        return None;
    }
    Some(ActiveModal::TrustSkin { skin })
}

fn name_dialog(
    ctx: &egui::Context,
    cx: &mut Ctx,
    title: String,
    action: String,
    mut text: String,
    mode: NameDialogMode,
    just_opened: bool,
) -> Option<ActiveModal> {
    let theme = cx.theme;
    let mut accept = false;
    let mut cancel = false;
    let r = modal(ctx, theme, 20.0, 0.55, |ui| {
        ui.set_width(340.0);
        ui.spacing_mut().item_spacing.y = 14.0;
        lbl(ui, &title, theme::font_bold(TEXT_LG), theme.ink);
        let resp = search_field(ui, cx.assets, theme, &mut text, "Name", None, 40.0, TEXT, just_opened);
        if just_opened {
            select_all(ui.ctx(), resp.id, text.chars().count());
        }
        if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            accept = true;
        }
        button_row(ui, |ui| {
            if brand_button(ui, cx.assets, theme, &action, None, false, !text.trim().is_empty()).clicked() {
                accept = true;
            }
            if brand_button(ui, cx.assets, theme, "Cancel", None, true, true).clicked() {
                cancel = true;
            }
        });
    });
    if r.should_close() || cancel {
        return None;
    }
    let name = text.trim().to_string();
    if accept && !name.is_empty() {
        match mode {
            NameDialogMode::Rename(id) => cx.core.library.rename_playlist(id, &name),
            NameDialogMode::Create(tracks) => {
                let id = cx.core.library.create_playlist(&name, &tracks);
                if !tracks.is_empty() {
                    cx.ui.toast(format!("Added {} to {name}", plural(tracks.len(), "song", "songs")), "info");
                } else {
                    cx.ui.navigate(Page::List(ListKind::Playlist { id }));
                }
            }
        }
        return None;
    }
    Some(ActiveModal::NameDialog { title, action, text, mode, just_opened: false })
}

fn playlist_picker(ctx: &egui::Context, cx: &mut Ctx, tracks: Vec<Track>) -> Option<ActiveModal> {
    let theme = cx.theme;
    let playlists = cx.core.library.playlists();
    let n = playlists.len() + 1;
    let content_h = n as f32 * 48.0 + (n as f32 - 1.0) * 2.0;
    let total_h = (content_h + 120.0).min(520.0);
    let title = if tracks.len() == 1 {
        format!("Add \"{}\" to", tracks[0].display_title())
    } else {
        format!("Add {} songs to", tracks.len())
    };
    let mut chosen: Option<Option<usize>> = None; // Some(None) is "New playlist"
    let r = modal(ctx, theme, 16.0, 0.55, |ui| {
        ui.set_width(348.0);
        ui.set_height(total_h - 32.0);
        ui.spacing_mut().item_spacing.y = 10.0;
        elided_title(ui, &title, theme);
        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for i in 0..n {
                let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 48.0), Sense::click());
                if resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    ui.painter().rect_filled(rect, theme.corner_radius(), theme.surface3);
                }
                focus_ring(ui, theme, &resp, theme.corner_radius());
                let thumb = Rect::from_min_size(pos2(rect.left() + 8.0, rect.center().y - 17.0), vec2(34.0, 34.0));
                let (name, count) = if i == 0 {
                    ui.painter().rect_filled(thumb, theme.corner_radius(), theme.surface4);
                    draw_icon(ui, cx.assets, Rect::from_center_size(thumb.center(), vec2(18.0, 18.0)), "plus", theme.success);
                    ("New playlist".to_string(), String::new())
                } else {
                    let p = &playlists[i - 1];
                    draw_mosaic(ui, cx.assets, theme, thumb, &p.covers, "list-music", theme.radius_large);
                    (p.name.clone(), p.count.to_string())
                };
                let mut right = rect.right();
                if !count.is_empty() {
                    let g = ui.painter().layout_no_wrap(count, theme::font_regular(TEXT_XS), theme.ink_muted);
                    right -= 10.0 + g.size().x;
                    ui.painter().galley(pos2(right, rect.center().y - g.size().y * 0.5), g, theme.ink_muted);
                    right -= 10.0;
                }
                let tr = Rect::from_min_max(pos2(thumb.right() + 10.0, rect.top()), pos2(right, rect.bottom()));
                paint_elided(ui, tr, &name, theme::font_regular(TEXT), theme.ink, false);
                if resp.clicked() {
                    chosen = Some(if i == 0 { None } else { Some(i - 1) });
                }
            }
        });
    });
    if let Some(c) = chosen {
        match c {
            None => {
                return Some(ActiveModal::NameDialog {
                    title: "New playlist".into(),
                    action: "Create".into(),
                    text: String::new(),
                    mode: NameDialogMode::Create(tracks),
                    just_opened: true,
                })
            }
            Some(i) => {
                let p = &playlists[i];
                let added = cx.core.library.add_to_playlist(p.id, &tracks);
                let what = if added == 1 { "1 song".to_string() } else { format!("{added} songs") };
                cx.ui.toast(format!("Added {what} to {}", p.name), "info");
            }
        }
        return None;
    }
    if r.should_close() {
        return None;
    }
    Some(ActiveModal::PlaylistPicker { tracks })
}

fn tag_editor(ctx: &egui::Context, cx: &mut Ctx, m: ActiveModal) -> Option<ActiveModal> {
    let ActiveModal::TagEditor { track, mut title, mut artist, mut album, mut album_artist, mut genre, mut year, mut track_no, just_opened } = m else {
        return None;
    };
    let theme = cx.theme;
    if just_opened {
        let num = |v: i32| if v == 0 { String::new() } else { v.to_string() };
        title = track.title.clone();
        artist = track.artist.clone();
        album = track.album.clone();
        album_artist = track.album_artist.clone();
        genre = track.genre.clone();
        year = num(track.year);
        track_no = num(track.track_no);
    }
    let mut save = false;
    let mut cancel = false;
    let r = modal(ctx, theme, 20.0, 0.55, |ui| {
        ui.set_width(420.0);
        ui.spacing_mut().item_spacing.y = 12.0;
        lbl(ui, "Edit tags", theme::font_bold(TEXT_LG), theme.ink);
        let path = if track.source == "local" { track.path.clone() } else { format!("Downloaded copy of {}", track.title) };
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 14.0), Sense::hover());
        paint_elided(ui, rect, &path, theme::font_regular(TEXT_XS), theme.ink_muted, true);
        let mut enter = false;
        let mut field = |ui: &mut Ui, assets: &mut crate::assets::Assets, label: &str, v: &mut String, first: bool| {
            ui.spacing_mut().item_spacing.y = 4.0;
            lbl(ui, label, theme::font_regular(TEXT_XS), theme.ink_secondary);
            let resp = search_field(ui, assets, theme, v, "", None, 40.0, TEXT, first && just_opened);
            if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                enter = true;
            }
        };
        ui.spacing_mut().item_spacing.y = 8.0;
        for (i, (label, v)) in [
            ("Title", &mut title),
            ("Artist", &mut artist),
            ("Album", &mut album),
            ("Album artist", &mut album_artist),
            ("Genre", &mut genre),
        ]
        .into_iter()
        .enumerate()
        {
            ui.vertical(|ui| field(ui, cx.assets, label, v, i == 0));
        }
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            let w = (ui.available_width() - 12.0) / 2.0;
            for (label, v) in [("Year", &mut year), ("Track", &mut track_no)] {
                ui.allocate_ui_with_layout(vec2(w, 10.0), Layout::top_down(Align::Min), |ui| {
                    ui.set_width(w);
                    field(ui, cx.assets, label, v, false);
                });
            }
        });
        ui.spacing_mut().item_spacing.y = 12.0;
        button_row(ui, |ui| {
            if brand_button(ui, cx.assets, theme, "Save", None, false, true).clicked() {
                save = true;
            }
            if brand_button(ui, cx.assets, theme, "Cancel", None, true, true).clicked() {
                cancel = true;
            }
        });
        if enter {
            save = true;
        }
    });
    if r.should_close() || cancel {
        return None;
    }
    if save {
        let old = |n: i32| if n == 0 { String::new() } else { n.to_string() };
        let mut changed = serde_json::Map::new();
        let mut text = |key: &str, new: &str, old: &str| {
            if new.trim() != old {
                changed.insert(key.into(), serde_json::Value::String(new.trim().to_string()));
            }
        };
        text("title", &title, &track.title);
        text("artist", &artist, &track.artist);
        text("album", &album, &track.album);
        text("albumArtist", &album_artist, &track.album_artist);
        text("genre", &genre, &track.genre);
        for (key, new, o) in [("year", &year, old(track.year)), ("trackNo", &track_no, old(track.track_no))] {
            if new.trim() != o {
                let n = new.trim().parse::<i64>().unwrap_or(0);
                changed.insert(key.into(), serde_json::Value::from(n));
            }
        }
        if !changed.is_empty() {
            if cx.core.library.edit_tags(&track, &changed) {
                cx.ui.toast("Tags saved", "info");
            } else {
                cx.ui.toast("Couldn't write tags to that file", "error");
            }
        }
        return None;
    }
    Some(ActiveModal::TagEditor { track, title, artist, album, album_artist, genre, year, track_no, just_opened: false })
}

fn heading(ui: &mut Ui, s: &str, size: f32, theme: &Theme, center: bool) {
    let rt = RichText::new(s).font(theme::font_bold(size)).color(theme.ink);
    let l = Label::new(rt).selectable(false);
    if center {
        ui.vertical_centered(|ui| ui.add(l));
    } else {
        ui.add(l);
    }
}

fn onboarding(ctx: &egui::Context, cx: &mut Ctx, mut step: usize) -> Option<ActiveModal> {
    const STEPS: usize = 3;
    let theme = cx.theme;
    let core = cx.core;
    let screen = ctx.content_rect();
    let width = 560.0f32.min(screen.width() - 48.0);
    let inner_w = width - 56.0;
    let max_body = (screen.height() - 48.0 - 56.0 - 40.0 - 22.0).max(100.0);
    let mut close = false;
    modal(ctx, theme, 28.0, 0.6, |ui| {
        ui.set_width(inner_w);
        ui.spacing_mut().item_spacing.y = 22.0;
        ScrollArea::vertical().auto_shrink([false, true]).max_height(max_body).show(ui, |ui| {
            ui.set_width(inner_w);
            ui.spacing_mut().item_spacing.y = 14.0;
            match step {
                0 => {
                    let (rect, _) = ui.allocate_exact_size(vec2(inner_w, 64.0), Sense::hover());
                    draw_logo(ui, cx.assets, Rect::from_center_size(rect.center(), vec2(64.0, 64.0)));
                    heading(ui, "Welcome to OrangPlayer", TEXT_XL + 4.0, theme, true);
                    centered(ui, "Your files, YouTube, YT Music, SoundCloud and Spotify in one player, with synced lyrics, offline downloads and skins. No ads and no accounts to make.", theme::font_regular(TEXT_LG), theme.ink_secondary);
                    centered(ui, "A few quick choices first. You can change them later in Settings.", theme::font_regular(TEXT), theme.ink_muted);
                }
                1 => {
                    heading(ui, "Your music", TEXT_XL, theme, false);
                    lbl(ui, "Folders are scanned for audio and video, and watched for new files.", theme::font_regular(TEXT_SM), theme.ink_secondary);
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
                    if brand_button(ui, cx.assets, theme, "Add folder", Some("folder"), true, true).clicked() {
                        cx.ui.push(UiAction::PickFolder);
                    }
                    ui.add_space(6.0);
                    let (rect, _) = ui.allocate_exact_size(vec2(inner_w, 1.0), Sense::hover());
                    ui.painter().rect_filled(rect, 0.0, theme.border);
                    let s = core.spotify.snapshot();
                    if s.available {
                        let left = row_trailing(ui, 40.0, 12.0, |ui| {
                            if s.logged_in {
                                let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                                draw_icon(ui, cx.assets, r, "check", theme::source_badge_info("spotify", theme).1);
                            } else {
                                let text = if s.busy { "Waiting for the browser" } else { "Log in" };
                                if brand_button(ui, cx.assets, theme, text, Some("log-in"), true, !s.busy).clicked() {
                                    core.spotify.login();
                                }
                            }
                        });
                        let sub = if !s.logged_in {
                            "Optional. Brings in your playlists, liked songs and lyrics. Free accounts play the YouTube match.".to_string()
                        } else {
                            let n = if s.name.is_empty() { "Logged in" } else { s.name.as_str() };
                            format!("{n}{}", if s.premium { ", Premium, plays in the app" } else { ", Free, plays the YouTube match" })
                        };
                        let g1 = ui.painter().layout_no_wrap("Spotify".into(), theme::font_semibold(TEXT), theme.ink);
                        let g2 = ui.painter().layout(sub, theme::font_regular(TEXT_SM), theme.ink_muted, left.width());
                        let h1 = g1.size().y;
                        let top = left.center().y - (h1 + 2.0 + g2.size().y) * 0.5;
                        ui.painter().galley(pos2(left.left(), top), g1, theme.ink);
                        ui.painter().galley(pos2(left.left(), top + h1 + 2.0), g2, theme.ink_muted);
                    }
                }
                _ => {
                    heading(ui, "Downloads", TEXT_XL, theme, false);
                    lbl(ui, "Downloaded songs and videos play first, so they work without a connection.", theme::font_regular(TEXT_SM), theme.ink_secondary);
                    let folder = core.downloads.folder();
                    let left = row_trailing(ui, 40.0, 5.0, |ui| {
                        if brand_button(ui, cx.assets, theme, "Change", None, true, true).clicked() {
                            cx.ui.push(UiAction::PickDownloadFolder);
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
                }
            }
        });
        let (rect, _) = ui.allocate_exact_size(vec2(inner_w, 40.0), Sense::hover());
        let mut x = rect.left();
        for i in 0..STEPS {
            let t = ctx.animate_bool_with_time(Id::unique("onb_dot").with(i), i == step, theme.normal_secs());
            let w = 6.0 + 12.0 * theme::ease_out_cubic(t);
            let color = if i == step { theme.primary } else { theme.border_strong };
            ui.painter().rect_filled(Rect::from_min_size(pos2(x, rect.center().y - 3.0), vec2(w, 6.0)), 3.0, color);
            x += w + 6.0;
        }
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(Layout::right_to_left(Align::Center)));
        child.spacing_mut().item_spacing.x = 8.0;
        let ui = &mut child;
        let shown = step;
        let last = step == STEPS - 1;
        let next = if last { "Start listening" } else if step == 0 { "Get started" } else { "Next" };
        if brand_button(ui, cx.assets, theme, next, None, false, true).clicked() {
            if last { close = true } else { step += 1 }
        }
        if shown == 0 {
            if brand_button(ui, cx.assets, theme, "Skip", None, true, true).clicked() {
                close = true;
            }
        } else if brand_button(ui, cx.assets, theme, "Back", None, true, true).clicked() {
            step -= 1;
        }
    });
    if close {
        let mut s = core.settings.lock().unwrap();
        s.onboarded = true;
        s.save();
        return None;
    }
    Some(ActiveModal::Onboarding { step })
}
