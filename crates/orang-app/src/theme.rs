use eframe::egui::{
    self, Color32, CornerRadius, FontFamily, FontId, Shadow, Stroke, TextStyle, ThemePreference,
    Visuals,
    style::{ScrollStyle, Selection, WidgetVisuals, Widgets},
};
use image::{RgbaImage, imageops::FilterType};
use std::collections::BTreeMap;

pub const TEXT_XS: f32 = 11.0;
pub const TEXT_SM: f32 = 12.0;
pub const TEXT: f32 = 13.0;
pub const TEXT_LG: f32 = 15.0;
pub const TEXT_XL: f32 = 20.0;
pub const TEXT_TITLE: f32 = 34.0;

pub const PRESET_IDS: &[&str] = &[
    "orang-dark",
    "orang-light",
    "amoled",
    "hyprland",
    "task",
    "lib",
    "christmas",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum PresetId {
    #[default]
    OrangDark,
    OrangLight,
    Amoled,
    Hyprland,
    Task,
    Lib,
    Christmas,
}

impl PresetId {
    pub fn from_id(id: &str) -> Self {
        match id {
            "orang-light" => PresetId::OrangLight,
            "amoled" => PresetId::Amoled,
            "hyprland" => PresetId::Hyprland,
            "task" => PresetId::Task,
            "lib" => PresetId::Lib,
            "christmas" => PresetId::Christmas,
            _ => PresetId::OrangDark,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Theme {
    pub id: &'static str,
    pub name: &'static str,
    pub from: &'static str,

    pub surface0: Color32,
    pub surface1: Color32,
    pub surface2: Color32,
    pub surface3: Color32,
    pub surface4: Color32,

    pub border: Color32,
    pub border_strong: Color32,

    pub ink: Color32,
    pub ink_secondary: Color32,
    pub ink_muted: Color32,
    pub ink_on_primary: Color32,

    pub primary: Color32,
    pub primary_hover: Color32,
    pub primary_active: Color32,
    pub primary_soft: Color32,

    pub success: Color32,
    pub warning: Color32,
    pub danger: Color32,
    pub info: Color32,

    pub dark: bool,
    pub radius: f32,
    pub radius_large: f32,
    pub radius_icon: f32,
    pub has_snow: bool,

    pub art: Color32,
    pub reduce_motion: bool,
    pub snow: bool,
    pub heavy_snow: bool,
}

impl Default for Theme {
    fn default() -> Self {
        Self::orang_dark()
    }
}

#[inline]
pub const fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

/// alpha comes first
#[inline]
pub const fn argb(a: u8, r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgba_unmultiplied_const(r, g, b, a)
}

/// #RRGGBB or #AARRGGBB
#[cfg(test)]
fn parse_hex(hex: &str) -> Option<Color32> {
    let s = hex.strip_prefix('#').unwrap_or(hex);
    match s.len() {
        6 => {
            let r = u8::from_str_radix(&s[0..2], 16).ok()?;
            let g = u8::from_str_radix(&s[2..4], 16).ok()?;
            let b = u8::from_str_radix(&s[4..6], 16).ok()?;
            Some(rgb(r, g, b))
        }
        8 => {
            let a = u8::from_str_radix(&s[0..2], 16).ok()?;
            let r = u8::from_str_radix(&s[2..4], 16).ok()?;
            let g = u8::from_str_radix(&s[4..6], 16).ok()?;
            let b = u8::from_str_radix(&s[6..8], 16).ok()?;
            Some(argb(a, r, g, b))
        }
        _ => None,
    }
}

impl Theme {
    pub const fn orang_dark() -> Self {
        let primary = rgb(0xff, 0x6a, 0x1a);
        Self {
            id: "orang-dark",
            name: "Orang Dark",
            from: "OrangChat",
            surface0: rgb(0x08, 0x09, 0x0c),
            surface1: rgb(0x0e, 0x0f, 0x13),
            surface2: rgb(0x14, 0x15, 0x1b),
            surface3: rgb(0x1c, 0x1e, 0x26),
            surface4: rgb(0x24, 0x26, 0x2f),
            border: rgb(0x21, 0x23, 0x2c),
            border_strong: rgb(0x35, 0x38, 0x45),
            ink: rgb(0xf3, 0xf4, 0xf7),
            ink_secondary: rgb(0xb0, 0xb3, 0xbf),
            ink_muted: rgb(0x8d, 0x90, 0x9c),
            ink_on_primary: rgb(0x1c, 0x0e, 0x02),
            primary,
            primary_hover: rgb(0xff, 0x83, 0x40),
            primary_active: rgb(0xee, 0x5d, 0x0e),
            primary_soft: argb(0x29, 0xff, 0x6a, 0x1a),
            success: rgb(0x3f, 0xbd, 0x6e),
            warning: rgb(0xe2, 0xab, 0x35),
            danger: rgb(0xf0, 0x55, 0x4c),
            info: rgb(0x4f, 0x9f, 0xf2),
            dark: true,
            radius: 5.0,
            radius_large: 7.0,
            radius_icon: 8.0,
            has_snow: false,
            art: primary,
            reduce_motion: false,
            snow: true,
            heavy_snow: false,
        }
    }

    pub const fn orang_light() -> Self {
        let base = Self::orang_dark();
        let primary = rgb(0xe8, 0x5d, 0x04);
        Self {
            id: "orang-light",
            name: "Orang Light",
            from: "OrangChat",
            surface0: rgb(0xe6, 0xe7, 0xec),
            surface1: rgb(0xee, 0xf0, 0xf4),
            surface2: rgb(0xf5, 0xf6, 0xf9),
            surface3: rgb(0xfb, 0xfb, 0xfd),
            surface4: rgb(0xff, 0xff, 0xff),
            border: rgb(0xe2, 0xe4, 0xea),
            border_strong: rgb(0xc7, 0xca, 0xd4),
            ink: rgb(0x14, 0x16, 0x1c),
            ink_secondary: rgb(0x51, 0x53, 0x5f),
            ink_muted: rgb(0x60, 0x62, 0x6d),
            ink_on_primary: rgb(0x1c, 0x0e, 0x02),
            primary,
            primary_hover: rgb(0xf5, 0x6c, 0x12),
            primary_active: rgb(0xcf, 0x52, 0x03),
            primary_soft: argb(0x1c, 0xe8, 0x5d, 0x04),
            success: rgb(0x2e, 0x9e, 0x4f),
            warning: rgb(0xb3, 0x82, 0x1d),
            danger: rgb(0xd1, 0x3b, 0x32),
            info: rgb(0x2f, 0x7f, 0xc2),
            dark: false,
            art: primary,
            ..base
        }
    }

    pub const fn amoled() -> Self {
        let base = Self::orang_dark();
        Self {
            id: "amoled",
            name: "AMOLED",
            from: "OrangChat",
            surface0: rgb(0x00, 0x00, 0x00),
            surface1: rgb(0x00, 0x00, 0x00),
            surface2: rgb(0x05, 0x05, 0x06),
            surface3: rgb(0x11, 0x12, 0x16),
            surface4: rgb(0x1a, 0x1b, 0x21),
            border: rgb(0x17, 0x18, 0x1d),
            border_strong: rgb(0x2a, 0x2c, 0x35),
            ..base
        }
    }

    pub const fn hyprland() -> Self {
        let base = Self::orang_dark();
        let primary = rgb(0xf1, 0x7f, 0x11);
        Self {
            id: "hyprland",
            name: "Hyprland",
            from: "OrangTheme",
            surface0: rgb(0x10, 0x10, 0x10),
            surface1: rgb(0x14, 0x14, 0x14),
            surface2: rgb(0x1a, 0x1a, 0x1a),
            surface3: rgb(0x2b, 0x2b, 0x2b),
            surface4: rgb(0x3d, 0x3d, 0x3d),
            border: rgb(0x2b, 0x2b, 0x2b),
            border_strong: rgb(0x63, 0x63, 0x63),
            ink: rgb(0xff, 0xff, 0xff),
            ink_secondary: rgb(0xb8, 0xb8, 0xb8),
            ink_muted: rgb(0x9a, 0x9a, 0x9a),
            ink_on_primary: rgb(0x12, 0x14, 0x16),
            primary,
            primary_hover: rgb(0xff, 0x7f, 0x00),
            primary_active: rgb(0xff, 0x55, 0x00),
            primary_soft: argb(0x55, 0x81, 0x42, 0x10),
            art: primary,
            ..base
        }
    }

    pub const fn task() -> Self {
        let base = Self::orang_dark();
        let primary = rgb(0xf9, 0x73, 0x16);
        Self {
            id: "task",
            name: "Task",
            from: "OrangTask",
            surface0: rgb(0x0f, 0x0f, 0x0f),
            surface1: rgb(0x14, 0x14, 0x14),
            surface2: rgb(0x16, 0x16, 0x16),
            surface3: rgb(0x1c, 0x1c, 0x1c),
            surface4: rgb(0x22, 0x22, 0x22),
            border: rgb(0x2a, 0x2a, 0x2a),
            border_strong: rgb(0x33, 0x33, 0x33),
            ink: rgb(0xff, 0xff, 0xff),
            ink_secondary: rgb(0x9c, 0xa3, 0xaf),
            ink_muted: rgb(0x85, 0x8c, 0x99),
            ink_on_primary: rgb(0x1c, 0x0e, 0x02),
            primary,
            primary_hover: rgb(0xea, 0x58, 0x0c),
            primary_active: rgb(0xc2, 0x41, 0x0c),
            primary_soft: argb(0x29, 0xf9, 0x73, 0x16),
            danger: rgb(0xef, 0x44, 0x44),
            radius: 0.0,
            radius_large: 0.0,
            radius_icon: 0.0,
            art: primary,
            ..base
        }
    }

    pub const fn lib() -> Self {
        let base = Self::orang_dark();
        let primary = rgb(0xff, 0x8c, 0x00);
        Self {
            id: "lib",
            name: "Lib",
            from: "OrangLib",
            surface0: rgb(0x0f, 0x0f, 0x14),
            surface1: rgb(0x14, 0x14, 0x17),
            surface2: rgb(0x1a, 0x1a, 0x1f),
            surface3: rgb(0x25, 0x25, 0x28),
            surface4: rgb(0x2a, 0x2a, 0x2e),
            border: rgb(0x3a, 0x3a, 0x3e),
            border_strong: rgb(0x4a, 0x4a, 0x4e),
            ink: rgb(0xe0, 0xe0, 0xe0),
            ink_secondary: rgb(0xa0, 0xa0, 0xa0),
            ink_muted: rgb(0x90, 0x90, 0x90),
            ink_on_primary: rgb(0x1a, 0x1a, 0x1f),
            primary,
            primary_hover: rgb(0xff, 0xa3, 0x33),
            primary_active: rgb(0xe6, 0x7e, 0x00),
            primary_soft: argb(0x26, 0xff, 0x8c, 0x00),
            radius: 6.0,
            radius_large: 12.0,
            radius_icon: 8.0,
            art: primary,
            ..base
        }
    }

    pub const fn christmas() -> Self {
        let base = Self::orang_dark();
        let primary = rgb(0x1f, 0x70, 0xe0);
        Self {
            id: "christmas",
            name: "Christmas",
            from: "KoiArt",
            surface0: rgb(0x0a, 0x12, 0x29),
            surface1: rgb(0x0d, 0x17, 0x33),
            surface2: rgb(0x10, 0x1d, 0x40),
            surface3: rgb(0x1c, 0x26, 0x3b),
            surface4: rgb(0x26, 0x32, 0x4c),
            border: rgb(0x1d, 0x29, 0x46),
            border_strong: rgb(0x33, 0x41, 0x5f),
            ink: rgb(0xf2, 0xf6, 0xfc),
            ink_secondary: rgb(0xb3, 0xc0, 0xd6),
            ink_muted: rgb(0x8d, 0x9c, 0xb8),
            ink_on_primary: rgb(0xff, 0xff, 0xff),
            primary,
            primary_hover: rgb(0x3d, 0x86, 0xec),
            primary_active: rgb(0x1a, 0x62, 0xc8),
            primary_soft: argb(0x2e, 0x1f, 0x70, 0xe0),
            info: rgb(0x40, 0x9c, 0xff),
            radius: 6.0,
            radius_large: 12.0,
            radius_icon: 8.0,
            has_snow: true,
            art: primary,
            ..base
        }
    }

    pub fn from_preset(id: &str) -> Self {
        Self::from_preset_id(PresetId::from_id(id))
    }

    pub const fn from_preset_id(id: PresetId) -> Self {
        match id {
            PresetId::OrangDark => Self::orang_dark(),
            PresetId::OrangLight => Self::orang_light(),
            PresetId::Amoled => Self::amoled(),
            PresetId::Hyprland => Self::hyprland(),
            PresetId::Task => Self::task(),
            PresetId::Lib => Self::lib(),
            PresetId::Christmas => Self::christmas(),
        }
    }

    #[cfg(test)]
    fn all_presets() -> [Self; 7] {
        [
            Self::orang_dark(),
            Self::orang_light(),
            Self::amoled(),
            Self::hyprland(),
            Self::task(),
            Self::lib(),
            Self::christmas(),
        ]
    }

    pub fn from_settings(settings: &orang_core::settings::AppSettings) -> Self {
        let mut t = Self::from_preset(&settings.preset);
        t.reduce_motion = settings.reduce_motion;
        t.snow = settings.snow;
        t.heavy_snow = settings.heavy_snow;
        t
    }

    #[inline]
    pub const fn snowing(&self) -> bool {
        self.has_snow && self.snow
    }

    #[inline]
    pub const fn fast_secs(&self) -> f32 {
        if self.reduce_motion { 0.0 } else { 0.090 }
    }

    #[inline]
    pub const fn normal_secs(&self) -> f32 {
        if self.reduce_motion { 0.0 } else { 0.200 }
    }

    #[inline]
    pub fn corner_radius(&self) -> CornerRadius {
        CornerRadius::same(self.radius.round().clamp(0.0, 255.0) as u8)
    }

    #[inline]
    pub fn corner_radius_large(&self) -> CornerRadius {
        CornerRadius::same(self.radius_large.round().clamp(0.0, 255.0) as u8)
    }
}

pub fn source_badge_info(source: &str, theme: &Theme) -> (&'static str, Color32) {
    match source {
        "local" => ("FILE", theme.info),
        "youtube" => ("YT", rgb(0xff, 0x3b, 0x3b)),
        "ytmusic" => ("YTM", rgb(0xff, 0x4e, 0x45)),
        "soundcloud" => ("SC", rgb(0xff, 0x77, 0x00)),
        "spotify" => ("SPOT", rgb(0x1e, 0xd7, 0x60)),
        _ => ("URL", theme.ink_muted),
    }
}

#[inline]
pub fn font_regular(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

#[inline]
pub fn font_medium(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("Inter-Medium".into()))
}

#[inline]
pub fn font_semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("Inter-SemiBold".into()))
}

#[inline]
pub fn font_bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("Inter-Bold".into()))
}

#[inline]
pub fn font_black(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("Inter-Black".into()))
}

#[inline]
pub fn alpha(c: Color32, a: f32) -> Color32 {
    let [r, g, b, _] = c.to_srgba_unmultiplied();
    Color32::from_rgba_unmultiplied(r, g, b, (a.clamp(0.0, 1.0) * 255.0).round() as u8)
}

pub fn tint(base: Color32, overlay: Color32) -> Color32 {
    let [br, bg, bb, ba] = base.to_srgba_unmultiplied();
    let [or, og, ob, oa] = overlay.to_srgba_unmultiplied();
    let a = oa as f32 / 255.0;
    let inv = 1.0 - a;
    let r = (or as f32 * a + br as f32 * inv).round().clamp(0.0, 255.0) as u8;
    let g = (og as f32 * a + bg as f32 * inv).round().clamp(0.0, 255.0) as u8;
    let b = (ob as f32 * a + bb as f32 * inv).round().clamp(0.0, 255.0) as u8;
    let out_a = ((oa as f32 + ba as f32 * inv).round()).clamp(0.0, 255.0) as u8;
    Color32::from_rgba_unmultiplied(r, g, b, out_a)
}

pub fn lighter(c: Color32, factor: f32) -> Color32 {
    if factor <= 0.0 {
        return c;
    }
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    let (h, mut s, mut v) = rgb_to_hsv(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0);
    if v == 0.0 && factor > 1.0 {
        v = ((factor - 1.0) * 0.25).clamp(0.0, 1.0);
    } else {
        v *= factor;
        if v > 1.0 {
            // too bright turns into less saturated
            let overflow = v - 1.0;
            s = (s - overflow).clamp(0.0, 1.0);
            v = 1.0;
        }
    }
    let (nr, ng, nb) = hsv_to_rgb(h, s, v);
    Color32::from_rgba_unmultiplied(
        (nr * 255.0).round() as u8,
        (ng * 255.0).round() as u8,
        (nb * 255.0).round() as u8,
        a,
    )
}

pub fn darker(c: Color32, factor: f32) -> Color32 {
    if factor <= 0.0 {
        return c;
    }
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    let (h, s, v) = rgb_to_hsv(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0);
    let (nr, ng, nb) = hsv_to_rgb(h, s, (v / factor).clamp(0.0, 1.0));
    Color32::from_rgba_unmultiplied(
        (nr * 255.0).round() as u8,
        (ng * 255.0).round() as u8,
        (nb * 255.0).round() as u8,
        a,
    )
}

pub fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let [ar, ag, ab, aa] = a.to_srgba_unmultiplied();
    let [br, bg, bb, ba] = b.to_srgba_unmultiplied();
    let lerp = |x: u8, y: u8| -> u8 {
        (x as f32 + (y as f32 - x as f32) * t)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    Color32::from_rgba_unmultiplied(lerp(ar, br), lerp(ag, bg), lerp(ab, bb), lerp(aa, ba))
}

#[inline]
pub fn ease_out_cubic(t: f32) -> f32 {
    let u = 1.0 - t.clamp(0.0, 1.0);
    1.0 - u * u * u
}

pub fn rgb_to_hsv(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let v = max;
    let s = if max > 0.0 { d / max } else { 0.0 };
    let h = if d == 0.0 {
        0.0
    } else if (max - r).abs() < f32::EPSILON {
        ((g - b) / d).rem_euclid(6.0) / 6.0
    } else if (max - g).abs() < f32::EPSILON {
        (((b - r) / d) + 2.0) / 6.0
    } else {
        (((r - g) / d) + 4.0) / 6.0
    };
    (h, s, v)
}

pub fn hsv_to_rgb(h: f32, s: f32, v: f32) -> (f32, f32, f32) {
    if s <= 0.0 {
        return (v, v, v);
    }
    let h6 = h.rem_euclid(1.0) * 6.0;
    let i = h6.floor() as i32;
    let f = h6 - i as f32;
    let p = v * (1.0 - s);
    let q = v * (1.0 - s * f);
    let t = v * (1.0 - s * (1.0 - f));
    match i % 6 {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    }
}

pub fn rgb_to_hsl(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) * 0.5;
    let d = max - min;
    if d == 0.0 {
        return (0.0, 0.0, l);
    }
    let s = d / (1.0 - (2.0 * l - 1.0).abs()).max(1e-6);
    let h = if (max - r).abs() < f32::EPSILON {
        ((g - b) / d).rem_euclid(6.0) / 6.0
    } else if (max - g).abs() < f32::EPSILON {
        (((b - r) / d) + 2.0) / 6.0
    } else {
        (((r - g) / d) + 4.0) / 6.0
    };
    (h, s.clamp(0.0, 1.0), l.clamp(0.0, 1.0))
}

pub fn hsl_to_rgb(h: f32, s: f32, l: f32) -> (f32, f32, f32) {
    if s <= 0.0 {
        return (l, l, l);
    }
    let q = if l < 0.5 {
        l * (1.0 + s)
    } else {
        l + s - l * s
    };
    let p = 2.0 * l - q;
    let hue_to_rgb = |mut t: f32| -> f32 {
        t = t.rem_euclid(1.0);
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    };
    (
        hue_to_rgb(h + 1.0 / 3.0),
        hue_to_rgb(h),
        hue_to_rgb(h - 1.0 / 3.0),
    )
}

/// averages the most vivid pixels of an 8x8 copy, none for a grey cover
pub fn sample_art_tint_rgba(img: &RgbaImage) -> Option<Color32> {
    if img.width() == 0 || img.height() == 0 {
        return None;
    }
    let small = image::imageops::resize(img, 8, 8, FilterType::Triangle);
    let mut px: Vec<([f32; 3], f32)> = Vec::with_capacity(64);
    for p in small.pixels() {
        let r = p[0] as f32 / 255.0;
        let g = p[1] as f32 / 255.0;
        let b = p[2] as f32 / 255.0;
        let (_, s, v) = rgb_to_hsv(r, g, b);
        let score = if v < 0.15 { 0.0 } else { s * v };
        px.push(([r, g, b], score));
    }
    px.sort_by(|a, b| b.1.total_cmp(&a.1));
    let top = &px[..px.len().min(6)];
    if top.is_empty() || top[0].1 < 0.12 {
        return None;
    }
    let mut r = 0.0f32;
    let mut g = 0.0f32;
    let mut b = 0.0f32;
    for (c, _) in top {
        r += c[0];
        g += c[1];
        b += c[2];
    }
    let n = top.len() as f32;
    let (h, s, l) = rgb_to_hsl(r / n, g / n, b / n);
    let (sr, sg, sb) = hsl_to_rgb(h, s.max(0.45), l.clamp(0.45, 0.62));
    Some(Color32::from_rgb(
        (sr * 255.0).round().clamp(0.0, 255.0) as u8,
        (sg * 255.0).round().clamp(0.0, 255.0) as u8,
        (sb * 255.0).round().clamp(0.0, 255.0) as u8,
    ))
}

#[derive(Debug, Clone)]
pub struct ArtTint {
    source: String,
    found: bool,
    sampled: Option<Color32>,
    current: Color32,
    from: Color32,
    target: Color32,
    anim_start: Option<f64>,
}

impl ArtTint {
    pub const DURATION_SECS: f64 = 0.6;

    pub fn new(primary: Color32) -> Self {
        Self {
            source: String::new(),
            found: false,
            sampled: None,
            current: primary,
            from: primary,
            target: primary,
            anim_start: None,
        }
    }

    pub fn set_sampled(
        &mut self,
        source: &str,
        sampled: Option<Color32>,
        fallback_primary: Color32,
        now_secs: f64,
        reduce_motion: bool,
    ) {
        let next_found = !source.is_empty() && sampled.is_some();
        let next_target = if next_found {
            sampled.unwrap_or(fallback_primary)
        } else {
            fallback_primary
        };
        if self.source != source {
            self.source.clear();
            self.source.push_str(source);
        }
        self.found = next_found;
        self.sampled = sampled;
        if next_target != self.target {
            if reduce_motion {
                self.from = next_target;
                self.current = next_target;
                self.target = next_target;
                self.anim_start = None;
            } else {
                self.from = self.current;
                self.target = next_target;
                self.anim_start = Some(now_secs);
            }
        }
    }

    /// the bool is true while it still moves
    pub fn update(
        &mut self,
        fallback_primary: Color32,
        now_secs: f64,
        reduce_motion: bool,
    ) -> (Color32, bool) {
        let desired = if self.found {
            self.sampled.unwrap_or(fallback_primary)
        } else {
            fallback_primary
        };
        if desired != self.target {
            if reduce_motion {
                self.from = desired;
                self.current = desired;
                self.target = desired;
                self.anim_start = None;
            } else {
                self.from = self.current;
                self.target = desired;
                self.anim_start = Some(now_secs);
            }
        }
        if let Some(start) = self.anim_start {
            if reduce_motion {
                self.current = self.target;
                self.anim_start = None;
                return (self.current, false);
            }
            let elapsed = (now_secs - start).max(0.0);
            let t = (elapsed / Self::DURATION_SECS).clamp(0.0, 1.0) as f32;
            self.current = lerp_color(self.from, self.target, t);
            if t >= 1.0 {
                self.current = self.target;
                self.anim_start = None;
                return (self.current, false);
            }
            return (self.current, true);
        }
        (self.current, false)
    }

    #[inline]
    pub fn found(&self) -> bool {
        self.found
    }
}

pub fn apply_egui_visuals(ctx: &egui::Context, theme: &Theme) {
    ctx.set_theme(if theme.dark {
        ThemePreference::Dark
    } else {
        ThemePreference::Light
    });

    let radius = theme.corner_radius();
    let radius_large = theme.corner_radius_large();
    let shadow_color = Color32::from_rgba_unmultiplied(0, 0, 0, if theme.dark { 128 } else { 46 });

    let mut visuals = if theme.dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };

    visuals.dark_mode = theme.dark;
    visuals.override_text_color = Some(theme.ink);
    visuals.weak_text_color = Some(theme.ink_muted);
    visuals.hyperlink_color = theme.primary;
    visuals.faint_bg_color = theme.surface1;
    visuals.extreme_bg_color = theme.surface3;
    visuals.text_edit_bg_color = Some(theme.surface3);
    visuals.warn_fg_color = theme.warning;
    visuals.error_fg_color = theme.danger;

    visuals.window_fill = theme.surface2;
    visuals.window_stroke = Stroke::new(1.0, theme.border_strong);
    visuals.window_corner_radius = radius_large;
    visuals.window_shadow = Shadow {
        offset: [0, 8],
        blur: 24,
        spread: 0,
        color: shadow_color,
    };

    visuals.menu_corner_radius = radius_large;
    visuals.panel_fill = theme.surface2;
    visuals.popup_shadow = Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 0,
        color: shadow_color,
    };

    visuals.selection = Selection {
        bg_fill: theme.primary_soft,
        stroke: Stroke::new(1.0, theme.ink),
    };
    visuals.text_cursor.stroke = Stroke::new(1.0, theme.ink);
    visuals.interact_cursor = Some(egui::CursorIcon::PointingHand);
    visuals.disabled_alpha = 0.5;
    visuals.image_loading_spinners = false;

    visuals.widgets = Widgets {
        noninteractive: WidgetVisuals {
            bg_fill: theme.surface4,
            weak_bg_fill: theme.surface2,
            bg_stroke: Stroke::new(1.0, theme.border),
            fg_stroke: Stroke::new(1.0, theme.ink),
            corner_radius: radius,
            expansion: 0.0,
        },
        inactive: WidgetVisuals {
            bg_fill: theme.surface4, // scroll bar handle
            weak_bg_fill: theme.surface3,
            bg_stroke: Stroke::new(1.0, theme.border),
            fg_stroke: Stroke::new(1.0, theme.ink),
            corner_radius: radius,
            expansion: 0.0,
        },
        hovered: WidgetVisuals {
            bg_fill: theme.border_strong,
            weak_bg_fill: theme.surface4,
            bg_stroke: Stroke::new(1.0, theme.border_strong),
            fg_stroke: Stroke::new(1.0, theme.ink),
            corner_radius: radius,
            expansion: 0.0,
        },
        active: WidgetVisuals {
            bg_fill: theme.border_strong,
            weak_bg_fill: theme.surface4,
            bg_stroke: Stroke::new(1.0, theme.primary),
            fg_stroke: Stroke::new(1.0, theme.ink),
            corner_radius: radius,
            expansion: 0.0,
        },
        open: WidgetVisuals {
            bg_fill: theme.surface3,
            weak_bg_fill: theme.surface3,
            bg_stroke: Stroke::new(1.0, theme.border_strong),
            fg_stroke: Stroke::new(1.0, theme.ink),
            corner_radius: radius,
            expansion: 0.0,
        },
    };

    let text_styles: BTreeMap<TextStyle, FontId> = [
        (TextStyle::Small, font_regular(TEXT_XS)),
        (TextStyle::Body, font_regular(TEXT)),
        (TextStyle::Button, font_regular(TEXT_SM)),
        (TextStyle::Heading, font_bold(TEXT_XL)),
        (TextStyle::Monospace, FontId::monospace(TEXT_SM)),
    ]
    .into();

    let mut scroll = ScrollStyle::floating();
    scroll.floating = true;
    scroll.bar_width = 6.0;
    scroll.floating_width = 6.0;
    scroll.floating_allocated_width = 0.0;
    scroll.bar_inner_margin = 2.0;
    scroll.bar_outer_margin = 2.0;
    scroll.handle_min_length = 24.0;
    scroll.foreground_color = false;
    scroll.dormant_background_opacity = 0.0;
    scroll.active_background_opacity = 0.0;
    scroll.interact_background_opacity = 0.0;
    scroll.dormant_handle_opacity = 0.0;
    scroll.active_handle_opacity = 0.9;
    scroll.interact_handle_opacity = 1.0;

    let anim_time = theme.normal_secs();

    ctx.options_mut(|o| o.input_options.line_scroll_speed = 48.0);
    ctx.all_styles_mut(|style| {
        style.visuals = visuals.clone();
        style.text_styles = text_styles.clone();
        style.animation_time = anim_time;
        style.interaction.tooltip_delay = 0.6;
        style.spacing.scroll = scroll;
        style.spacing.tooltip_width = 360.0;
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preset_inheritance_and_argb_hex() {
        let dark = Theme::from_preset("orang-dark");
        assert_eq!(dark.primary, rgb(0xff, 0x6a, 0x1a));
        assert_eq!(dark.primary_soft, argb(0x29, 0xff, 0x6a, 0x1a));
        assert_eq!(parse_hex("#29ff6a1a"), Some(dark.primary_soft));
        assert_eq!(dark.radius, 5.0);
        assert_eq!(dark.radius_large, 7.0);
        assert_eq!(dark.radius_icon, 8.0);
        assert!(!dark.has_snow);

        let amoled = Theme::from_preset("amoled");
        assert_eq!(amoled.surface0, rgb(0, 0, 0));
        assert_eq!(amoled.primary, dark.primary);
        assert_eq!(amoled.radius, dark.radius);

        let task = Theme::from_preset("task");
        assert_eq!(task.radius, 0.0);
        assert_eq!(task.radius_large, 0.0);
        assert_eq!(task.radius_icon, 0.0);
        assert_eq!(task.danger, rgb(0xef, 0x44, 0x44));
        assert_eq!(task.primary_soft, argb(0x29, 0xf9, 0x73, 0x16));

        let xmas = Theme::from_preset("christmas");
        assert!(xmas.has_snow);
        assert!(xmas.snowing());
        assert_eq!(xmas.primary, rgb(0x1f, 0x70, 0xe0));
        assert_eq!(xmas.primary_soft, argb(0x2e, 0x1f, 0x70, 0xe0));

        let light = Theme::from_preset("orang-light");
        assert!(!light.dark);
        assert_eq!(light.radius, 5.0);
        assert_eq!(light.primary_soft, argb(0x1c, 0xe8, 0x5d, 0x04));

        assert_eq!(Theme::all_presets().len(), PRESET_IDS.len());
    }

    #[test]
    fn art_tint_samples_vivid_and_rejects_grey() {
        let grey = RgbaImage::from_pixel(16, 16, image::Rgba([120, 120, 120, 255]));
        assert_eq!(sample_art_tint_rgba(&grey), None);

        let vivid = RgbaImage::from_pixel(16, 16, image::Rgba([255, 80, 10, 255]));
        let c = sample_art_tint_rgba(&vivid).expect("vivid orange should sample");
        let [r, g, b, a] = c.to_srgba_unmultiplied();
        assert_eq!(a, 255);
        assert!(r > g && g > b);

        let mut anim = ArtTint::new(rgb(0xff, 0x6a, 0x1a));
        anim.set_sampled("cover://1", Some(rgb(0x20, 0x80, 0xff)), rgb(0xff, 0x6a, 0x1a), 1.0, false);
        let (mid, running) = anim.update(rgb(0xff, 0x6a, 0x1a), 1.3, false);
        assert!(running);
        assert_ne!(mid, rgb(0xff, 0x6a, 0x1a));
        let (end, done) = anim.update(rgb(0xff, 0x6a, 0x1a), 1.7, false);
        assert!(!done);
        assert_eq!(end, rgb(0x20, 0x80, 0xff));
    }

    #[test]
    fn source_badge_colors() {
        let t = Theme::orang_dark();
        assert_eq!(source_badge_info("local", &t), ("FILE", t.info));
        assert_eq!(source_badge_info("youtube", &t), ("YT", rgb(0xff, 0x3b, 0x3b)));
        assert_eq!(source_badge_info("ytmusic", &t), ("YTM", rgb(0xff, 0x4e, 0x45)));
        assert_eq!(source_badge_info("soundcloud", &t), ("SC", rgb(0xff, 0x77, 0x00)));
        assert_eq!(source_badge_info("spotify", &t), ("SPOT", rgb(0x1e, 0xd7, 0x60)));
        assert_eq!(source_badge_info("url", &t), ("URL", t.ink_muted));
    }
}
