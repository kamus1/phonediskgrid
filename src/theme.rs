//! Colours, fonts and the look of the window.

use std::sync::Arc;

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke, Theme,
    Visuals, vec2,
};

use crate::tree::{Id, Kind, Tree};

pub struct Palette {
    pub surface: Color32,
    pub panel: Color32,
    pub raised: Color32,
    pub ink: Color32,
    pub muted: Color32,
    pub line: Color32,
    pub wrong: Color32,
    kinds: [Color32; 8],
    dark: bool,
}

const fn hex(c: u32) -> Color32 {
    Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

const LIGHT: Palette = Palette {
    surface: hex(0xffffff),
    panel: hex(0xf4f4f2),
    raised: hex(0xffffff),
    ink: hex(0x191919),
    muted: hex(0x666666),
    line: hex(0xdededb),
    wrong: hex(0xdc3c3d),
    kinds: [
        hex(0x6aabf1),
        hex(0x2370cd),
        hex(0xf47230),
        hex(0x00b894),
        hex(0x7d7d7a),
        hex(0xb4b4b0),
        hex(0x9a9a96),
        hex(0xf0b400),
    ],
    dark: false,
};

const DARK: Palette = Palette {
    surface: hex(0x191919),
    panel: hex(0x232322),
    raised: hex(0x343432),
    ink: hex(0xefefef),
    muted: hex(0x9c9c9c),
    line: hex(0x3a3a38),
    wrong: hex(0xe5605f),
    kinds: [
        hex(0x6aabf1),
        hex(0x2370cd),
        hex(0xe76624),
        hex(0x00a888),
        hex(0x70706d),
        hex(0xa3a39f),
        hex(0x868682),
        hex(0xe3ae1c),
    ],
    dark: true,
};

impl Palette {
    pub fn of(theme: Theme) -> &'static Self {
        match theme {
            Theme::Dark => &DARK,
            Theme::Light => &LIGHT,
        }
    }

    pub fn kind(&self, kind: Kind) -> Color32 {
        self.kinds[kind as usize]
    }

    /// The colour of its app, or else the one of its kind.
    pub fn item(&self, tree: &Tree, id: Id) -> Color32 {
        match tree.tint(id) {
            Some(tint) if self.dark => tint.dark,
            Some(tint) => tint.light,
            None => self.kind(tree[id].kind),
        }
    }

    /// Behind the squares of a folder: its colour, almost gone.
    pub fn behind(&self, tree: &Tree, id: Id) -> Color32 {
        self.item(tree, id).lerp_to_gamma(self.surface, 0.76)
    }

    /// Black or white, whichever reads better on `back`.
    pub fn ink_on(back: Color32) -> Color32 {
        let part = |c: u8| {
            let c = f32::from(c) / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        let light = 0.2126 * part(back.r()) + 0.7152 * part(back.g()) + 0.0722 * part(back.b());
        if 1.05 / (light + 0.05) > (light + 0.05) / 0.05 {
            Color32::WHITE
        } else {
            Color32::BLACK
        }
    }
}

pub fn text(size: f32) -> FontId {
    FontId::proportional(size)
}

pub fn strong(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("strong".into()))
}

pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let fallback = fonts.families[&FontFamily::Proportional].clone();
    for (name, bytes, family) in [
        (
            "Inter",
            &include_bytes!("../assets/Inter-Regular.ttf")[..],
            FontFamily::Proportional,
        ),
        (
            "Inter SemiBold",
            &include_bytes!("../assets/Inter-SemiBold.ttf")[..],
            FontFamily::Name("strong".into()),
        ),
    ] {
        fonts
            .font_data
            .insert(name.into(), Arc::new(FontData::from_static(bytes)));
        let list = [name.to_owned()].into_iter().chain(fallback.clone());
        fonts.families.insert(family, list.collect());
    }
    ctx.set_fonts(fonts);

    for theme in [Theme::Light, Theme::Dark] {
        let p = Palette::of(theme);
        let mut v = match theme {
            Theme::Dark => Visuals::dark(),
            Theme::Light => Visuals::light(),
        };
        v.panel_fill = p.surface;
        v.window_fill = p.surface;
        v.window_stroke = Stroke::new(1.0, p.line);
        v.menu_corner_radius = CornerRadius::same(10);
        v.override_text_color = Some(p.ink);
        v.weak_text_color = Some(p.muted);
        v.extreme_bg_color = p.panel;
        v.popup_shadow.color = Color32::from_black_alpha(match theme {
            Theme::Dark => 110,
            Theme::Light => 40,
        });
        ctx.set_visuals_of(theme, v);
    }
    ctx.all_styles_mut(|s| {
        s.interaction.tooltip_delay = 0.0;
        s.interaction.show_tooltips_only_when_still = false;
        s.interaction.selectable_labels = false;
        s.spacing.item_spacing = vec2(8.0, 6.0);
        s.spacing.menu_margin = egui::Margin::symmetric(12, 9);
        s.spacing.scroll = egui::style::ScrollStyle::thin();
    });
}
