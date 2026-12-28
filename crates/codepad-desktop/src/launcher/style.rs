use codepad_core::{Project, SessionStatus};
use gpui_kit::{
    App, Div, FontWeight, SharedString,
    assets::IconName as Glyph,
    component::{Icon, Sizable, Theme, ThemeMode},
    div,
    prelude::*,
    px,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ColorToken {
    Bg,
    Rail,
    Panel,
    Hover,
    Border,
    Text,
    Soft,
    Muted,
    Blue,
    Selected,
    Green,
    Amber,
    Red,
    Magenta,
    Cyan,
    ErrorBg,
}

pub const BG: ColorToken = ColorToken::Bg;
pub const RAIL: ColorToken = ColorToken::Rail;
pub const PANEL: ColorToken = ColorToken::Panel;
pub const HOVER: ColorToken = ColorToken::Hover;
pub const BORDER: ColorToken = ColorToken::Border;
pub const TEXT: ColorToken = ColorToken::Text;
pub const SOFT: ColorToken = ColorToken::Soft;
pub const MUTED: ColorToken = ColorToken::Muted;
pub const BLUE: ColorToken = ColorToken::Blue;
pub const SELECTED: ColorToken = ColorToken::Selected;
pub const GREEN: ColorToken = ColorToken::Green;
pub const AMBER: ColorToken = ColorToken::Amber;
pub const RED: ColorToken = ColorToken::Red;
pub const MAGENTA: ColorToken = ColorToken::Magenta;
pub const CYAN: ColorToken = ColorToken::Cyan;
pub const ERROR_BG: ColorToken = ColorToken::ErrorBg;

#[derive(Clone, Copy)]
pub(super) struct Palette {
    pub background: u32,
    pub rail: u32,
    pub panel: u32,
    pub hover: u32,
    pub selected: u32,
    pub border: u32,
    pub error_bg: u32,
    pub text: u32,
    pub soft: u32,
    pub muted: u32,
    pub accent: u32,
    pub primary: u32,
    pub primary_fg: u32,
    pub green: u32,
    pub amber: u32,
    pub red: u32,
    pub magenta: u32,
    pub cyan: u32,
}

#[derive(Clone, Copy)]
pub(super) struct Scheme {
    pub name: &'static str,
    pub light: bool,
    pub palette: Palette,
}

const DARK_TINTS: [u32; 6] = [0x7cb9f8, 0x66d4a3, 0xf0b768, 0xb8a3f5, 0xf08fa3, 0x68cdd9];
const LIGHT_TINTS: [u32; 6] = [0x1d5eb5, 0x157347, 0x995408, 0x5c3ec2, 0xb02a4e, 0x0e6f82];

pub(super) const SCHEMES: [Scheme; 6] = [
    Scheme {
        name: "Tokyo Night",
        light: false,
        palette: Palette {
            background: 0x10121b,
            rail: 0x151824,
            panel: 0x1b1f2e,
            hover: 0x262c40,
            selected: 0x253556,
            border: 0x2e354b,
            error_bg: 0x3d2d37,
            text: 0xe5e9fb,
            soft: 0xb4beda,
            muted: 0x9aa7c3,
            accent: 0x96b6ff,
            primary: 0x4666d4,
            primary_fg: 0xffffff,
            green: 0x71dac3,
            amber: 0xf0c077,
            red: 0xff8ca3,
            magenta: 0xc08bd4,
            cyan: 0x36b6c2,
        },
    },
    Scheme {
        name: "Graphite",
        light: false,
        palette: Palette {
            background: 0x191a1c,
            rail: 0x141517,
            panel: 0x202124,
            hover: 0x242629,
            selected: 0x32302b,
            border: 0x313337,
            error_bg: 0x3d2a29,
            text: 0xf0efe9,
            soft: 0xc6c6c4,
            muted: 0x9a9ca0,
            accent: 0xf0bc75,
            primary: 0xeeb978,
            primary_fg: 0x251b10,
            green: 0x80c6a0,
            amber: 0xf0c077,
            red: 0xed9187,
            magenta: 0xc59be0,
            cyan: 0x6ec3c9,
        },
    },
    Scheme {
        name: "Gruvbox",
        light: false,
        palette: Palette {
            background: 0x222120,
            rail: 0x282828,
            panel: 0x322f2c,
            hover: 0x3c3836,
            selected: 0x443522,
            border: 0x51493e,
            error_bg: 0x472824,
            text: 0xebdbb2,
            soft: 0xd5c4a1,
            muted: 0xafa18e,
            accent: 0xffa955,
            primary: 0xad4d12,
            primary_fg: 0xffffff,
            green: 0xb8bb26,
            amber: 0xfabd2f,
            red: 0xfc7d6e,
            magenta: 0xd68ea2,
            cyan: 0x8ec07c,
        },
    },
    Scheme {
        name: "Everforest",
        light: false,
        palette: Palette {
            background: 0x23292d,
            rail: 0x272e33,
            panel: 0x2f393d,
            hover: 0x354146,
            selected: 0x31453a,
            border: 0x455358,
            error_bg: 0x452d30,
            text: 0xd3c6aa,
            soft: 0xb9b09a,
            muted: 0xa7b0aa,
            accent: 0xa7c080,
            primary: 0x4b714a,
            primary_fg: 0xffffff,
            green: 0xa7c080,
            amber: 0xdbbc7f,
            red: 0xeb9899,
            magenta: 0xd79db9,
            cyan: 0x83c092,
        },
    },
    Scheme {
        name: "Nord",
        light: false,
        palette: Palette {
            background: 0x262c38,
            rail: 0x2e3440,
            panel: 0x363f50,
            hover: 0x3c475a,
            selected: 0x2d455b,
            border: 0x49576d,
            error_bg: 0x452f37,
            text: 0xeceff4,
            soft: 0xd8dee9,
            muted: 0xabb6c8,
            accent: 0x88c0d0,
            primary: 0x346c86,
            primary_fg: 0xffffff,
            green: 0xa3be8c,
            amber: 0xebcb8b,
            red: 0xf0a1a8,
            magenta: 0xc9aec4,
            cyan: 0x88c0d0,
        },
    },
    Scheme {
        name: "Daylight",
        light: true,
        palette: Palette {
            background: 0xf7f6f2,
            rail: 0xefefeb,
            panel: 0xffffff,
            hover: 0xe5e9ed,
            selected: 0xd9e5ff,
            border: 0xd8dbe2,
            error_bg: 0xffe5ea,
            text: 0x182331,
            soft: 0x3c4958,
            muted: 0x566479,
            accent: 0x2458bb,
            primary: 0x2458bb,
            primary_fg: 0xffffff,
            green: 0x126845,
            amber: 0x935300,
            red: 0xb0263a,
            magenta: 0x883997,
            cyan: 0x006c75,
        },
    },
];

pub(super) const LIGHT_SCHEME: &str = "Daylight";
const DEFAULT_SCHEME: Scheme = SCHEMES[1];
thread_local! { static CURRENT: std::cell::Cell<Scheme> = const {std::cell::Cell::new(DEFAULT_SCHEME)}; }

pub(super) fn rgb(token: ColorToken) -> gpui_kit::Rgba {
    let p = CURRENT.get().palette;
    gpui_kit::rgb(match token {
        ColorToken::Bg => p.background,
        ColorToken::Rail => p.rail,
        ColorToken::Panel => p.panel,
        ColorToken::Hover => p.hover,
        ColorToken::Selected => p.selected,
        ColorToken::Border => p.border,
        ColorToken::ErrorBg => p.error_bg,
        ColorToken::Text => p.text,
        ColorToken::Soft => p.soft,
        ColorToken::Muted => p.muted,
        ColorToken::Blue => p.accent,
        ColorToken::Green => p.green,
        ColorToken::Amber => p.amber,
        ColorToken::Red => p.red,
        ColorToken::Magenta => p.magenta,
        ColorToken::Cyan => p.cyan,
    })
}

pub fn theme(cx: &mut App) {
    apply_theme(DEFAULT_SCHEME.name, cx);
}

pub(super) fn scheme(name: &str) -> Scheme {
    SCHEMES
        .into_iter()
        .find(|scheme| scheme.name == name)
        .unwrap_or(DEFAULT_SCHEME)
}

pub(super) fn apply_theme(name: &str, cx: &mut App) {
    let selected = scheme(name);
    CURRENT.set(selected);
    let mode = if selected.light {
        ThemeMode::Light
    } else {
        ThemeMode::Dark
    };
    Theme::change(mode, None, cx);
    Theme::update(cx, |theme| {
        theme.radius = px(5.);
        theme.shadow = false;
        let colors = &mut theme.colors;
        colors.background = rgb(RAIL).into();
        colors.foreground = rgb(TEXT).into();
        colors.border = rgb(BORDER).into();
        colors.input = rgb(BORDER).into();
        let primary = gpui_kit::rgb(selected.palette.primary);
        colors.primary = primary.into();
        colors.primary_hover = primary.blend(gpui_kit::rgba(0xffffff20)).into();
        colors.primary_active = primary.blend(gpui_kit::rgba(0x00000020)).into();
        colors.primary_foreground = gpui_kit::rgb(selected.palette.primary_fg).into();
        colors.secondary = rgb(HOVER).into();
        colors.secondary_foreground = rgb(TEXT).into();
        colors.secondary_hover = rgb(SELECTED).into();
        colors.muted_foreground = rgb(MUTED).into();
        colors.ring = rgb(BLUE).into();
        colors.button_primary = colors.primary;
        colors.button_primary_hover = colors.primary_hover;
        colors.button_primary_active = colors.primary_active;
        colors.button_primary_foreground = colors.primary_foreground;
        colors.button = rgb(PANEL).into();
        colors.button_hover = rgb(HOVER).into();
        colors.button_active = rgb(SELECTED).into();
        colors.button_foreground = rgb(TEXT).into();
        colors.button_secondary = rgb(HOVER).into();
        colors.button_secondary_hover = rgb(BORDER).into();
        colors.button_secondary_active = rgb(SELECTED).into();
        colors.button_secondary_foreground = rgb(TEXT).into();
        colors.popover = rgb(PANEL).into();
        colors.popover_foreground = colors.foreground;
        colors.list = colors.popover;
        colors.list_hover = rgb(HOVER).into();
        colors.list_active = rgb(SELECTED).into();
        colors.accent = rgb(HOVER).into();
        colors.accent_foreground = colors.foreground;
        colors.muted = rgb(HOVER).into();
    });
}

pub(super) fn icon_box(icon: Glyph, color: ColorToken, size: f32) -> Div {
    row()
        .flex_shrink_0()
        .size(px(size))
        .justify_center()
        .child(glyph(icon, size * 0.55, color))
}

pub(super) fn count_label(count: usize) -> Div {
    label(count.to_string())
        .text_size(px(11.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(SOFT))
        .pl_1()
}

pub fn row() -> Div {
    div().flex().items_center()
}
pub fn column() -> Div {
    div().flex().flex_col()
}
pub fn mono_label(text: impl Into<SharedString>, cx: &App) -> Div {
    label(text)
        .font_family(Theme::global(cx).mono_font_family.clone())
        .text_size(px(12.5))
}
pub fn label(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(12.5))
        .text_color(rgb(MUTED))
        .truncate()
        .child(text.into())
}
pub fn heading(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(15.))
        .font_weight(FontWeight::SEMIBOLD)
        .truncate()
        .child(text.into())
}
pub fn caption(text: impl Into<SharedString>) -> Div {
    label(text)
        .text_size(px(11.))
        .font_weight(FontWeight::SEMIBOLD)
}
pub fn glyph(name: Glyph, size: f32, tint: ColorToken) -> Icon {
    Icon::new(name).with_size(px(size)).text_color(rgb(tint))
}
pub fn section() -> Div {
    column().pb_5().border_b_1().border_color(rgb(BORDER))
}

pub fn tile() -> Div {
    column()
        .bg(rgb(PANEL))
        .border_1()
        .border_color(rgb(BORDER))
        .rounded(px(6.))
}
pub fn dot(color: ColorToken) -> Div {
    div()
        .size(px(6.))
        .flex_shrink_0()
        .rounded_full()
        .bg(rgb(color))
}

fn project_tint(id: &str) -> u32 {
    let colors = if CURRENT.get().light {
        LIGHT_TINTS
    } else {
        DARK_TINTS
    };
    let hash = id.bytes().fold(0u32, |hash, byte| {
        hash.wrapping_mul(31).wrapping_add(u32::from(byte))
    });
    colors[hash as usize % colors.len()]
}

#[derive(Debug, PartialEq)]
enum ProjectIcon {
    Symbol(Glyph),
    Text(String),
}

fn project_icon(name: &str, category: &str, icon: &str) -> ProjectIcon {
    if !icon.trim().is_empty() {
        return ProjectIcon::Text(icon.trim().to_owned());
    }
    ProjectIcon::Symbol(match category.trim().to_ascii_lowercase().as_str() {
        "web" | "website" => Glyph::Globe,
        "desktop" => Glyph::Monitor,
        "infra" | "server" => Glyph::Server,
        "rust" => Glyph::Box,
        "python" => Glyph::FileCode,
        "node" | "node.js" => Glyph::Hexagon,
        "go" => Glyph::Wind,
        ".net" | "dotnet" => Glyph::Blocks,
        "java" => Glyph::Coffee,
        "typescript" | "javascript" => Glyph::Braces,
        "api" | "backend" => Glyph::Webhook,
        "mobile" => Glyph::Smartphone,
        "cli" | "terminal" => Glyph::SquareTerminal,
        "library" | "package" => Glyph::Package,
        "game" | "games" => Glyph::Gamepad2,
        _ => match name.trim().chars().next() {
            Some(initial) => return ProjectIcon::Text(initial.to_uppercase().collect()),
            None => Glyph::FolderCode,
        },
    })
}

pub fn badge(project: &Project, large: bool) -> Div {
    project_badge(
        &project.id,
        &project.name,
        &project.category,
        &project.icon,
        large,
    )
}

pub(super) fn project_badge(id: &str, name: &str, category: &str, icon: &str, large: bool) -> Div {
    let tint = project_tint(id);
    let size = if large { 36. } else { 28. };
    let mark = row()
        .flex_shrink_0()
        .size(px(size))
        .rounded(px(if large { 8. } else { 6. }))
        .bg(rgb(BG).blend(gpui_kit::rgba((tint << 8) | 0x22)))
        .justify_center()
        .overflow_hidden()
        .text_color(gpui_kit::rgb(tint));
    match project_icon(name, category, icon) {
        ProjectIcon::Symbol(symbol) => mark.child(
            Icon::new(symbol)
                .with_size(px(if large { 21. } else { 17. }))
                .text_color(gpui_kit::rgb(tint)),
        ),
        ProjectIcon::Text(text) => {
            let font_size = match (large, text.chars().count() > 1) {
                (true, false) => 19.,
                (true, true) => 15.,
                (false, false) => 15.,
                (false, true) => 12.,
            };
            mark.text_size(px(font_size))
                .font_weight(FontWeight::SEMIBOLD)
                .child(text)
        }
    }
}

pub fn status(state: SessionStatus) -> Div {
    let (name, color) = match state {
        SessionStatus::Running => ("Running", GREEN),
        SessionStatus::Building => ("Building", BLUE),
        SessionStatus::Stopping => ("Stopping", AMBER),
        SessionStatus::Finished => ("Finished", GREEN),
        SessionStatus::Failed => ("Failed", RED),
        SessionStatus::Stopped => ("Stopped", MUTED),
        SessionStatus::Untracked => ("Untracked", MUTED),
    };
    row()
        .flex_shrink_0()
        .gap_2()
        .text_size(px(12.))
        .text_color(rgb(color))
        .child(dot(color))
        .child(name)
}

pub(super) fn duration_text(seconds: u64) -> String {
    let minutes = seconds / 60;
    match minutes {
        0 => format!("{seconds}s"),
        1..60 => format!("{minutes}m {:02}s", seconds % 60),
        _ => format!("{}h {:02}m", minutes / 60, minutes % 60),
    }
}

pub(super) fn display_project_text(text: &str, folder: &str) -> String {
    if cfg!(windows) && folder.starts_with(r"\\?\") {
        text.replace(folder, &codepad_core::external_path(folder))
    } else {
        text.to_owned()
    }
}

pub fn path_text(path: &str, columns: usize) -> String {
    use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};
    let display = codepad_core::display_path(path);
    if display.width() <= columns {
        return display;
    }
    let separators = ['/', '\\'];
    let trimmed = display.trim_end_matches(separators);
    let root = match trimmed.find(separators) {
        Some(0) if trimmed.starts_with(r"\\") => r"\\",
        Some(0) => &trimmed[..1],
        Some(2) if trimmed.as_bytes()[1] == b':' => &trimmed[..3],
        _ => "",
    };
    let available = columns.saturating_sub(root.width() + 1);
    let mut start = trimmed.len();
    let mut used = 0;
    let mut boundary = None;
    for (index, ch) in trimmed.char_indices().rev() {
        used += ch.width().unwrap_or(0);
        if used > available {
            break;
        }
        start = index;
        if separators.contains(&ch) {
            boundary = Some(index);
        }
    }
    format!("{root}…{}", &trimmed[boundary.unwrap_or(start)..])
}

pub(super) fn wrapped_path(path: &str, cx: &App) -> Div {
    let mut text = String::with_capacity(path.len());
    let drive_path = cfg!(windows)
        && path.as_bytes().get(1) == Some(&b':')
        && path.as_bytes().first().is_some_and(u8::is_ascii_alphabetic);
    for ch in path.chars() {
        let ch = if drive_path && ch == '/' { '\\' } else { ch };
        text.push(ch);
        if matches!(ch, '\\' | '/') {
            text.push('\u{200b}');
        }
    }
    div()
        .min_w_0()
        .flex_1()
        .text_size(px(12.5))
        .font_family(Theme::global(cx).mono_font_family.clone())
        .text_color(rgb(SOFT))
        .child(text)
}

impl Scheme {
    pub(super) fn swatch(self) -> Div {
        let p = self.palette;
        row()
            .w(px(44.))
            .h(px(28.))
            .rounded(px(4.))
            .overflow_hidden()
            .bg(gpui_kit::rgb(p.background))
            .border_1()
            .border_color(gpui_kit::rgb(p.border))
            .child(div().w(px(11.)).h_full().bg(gpui_kit::rgb(p.rail)))
            .child(
                column()
                    .ml_1()
                    .gap(px(3.))
                    .child(div().w(px(15.)).h(px(3.)).bg(gpui_kit::rgb(p.accent)))
                    .child(div().w(px(22.)).h(px(3.)).bg(gpui_kit::rgb(p.border)))
                    .child(div().w(px(18.)).h(px(3.)).bg(gpui_kit::rgb(p.border))),
            )
    }
}

pub(super) fn keycap(key: impl Into<SharedString>) -> Div {
    label(key)
        .text_size(px(11.5))
        .text_color(rgb(SOFT))
        .px(px(5.))
        .py(px(1.))
        .rounded(px(4.))
        .bg(rgb(PANEL))
        .border_1()
        .border_color(rgb(BORDER))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_light_scheme_exists() {
        assert!(scheme(LIGHT_SCHEME).light);
    }

    #[test]
    fn every_scheme_has_distinct_surface_hover_selected_and_border_colors() {
        for scheme in SCHEMES {
            let p = scheme.palette;
            assert_ne!(p.background, p.panel, "{} background == panel", scheme.name);
            assert_ne!(p.hover, p.border, "{} hover == border", scheme.name);
            assert_ne!(p.selected, p.border, "{} selected == border", scheme.name);
            assert_ne!(p.hover, p.selected, "{} hover == selected", scheme.name);
            assert_ne!(p.text, p.background, "{} text == background", scheme.name);
        }
    }

    fn contrast(a: u32, b: u32) -> f32 {
        let luminance = |color: u32| {
            let channel = |shift: u32| {
                let value = (color >> shift & 0xff) as f32 / 255.;
                if value <= 0.04045 {
                    value / 12.92
                } else {
                    ((value + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
        };
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn text_is_readable_on_every_surface_in_every_scheme() {
        let mut failures = Vec::new();
        for scheme in SCHEMES {
            let p = scheme.palette;
            let mut check = |names: &str, text: u32, surface: u32| {
                let ratio = contrast(text, surface);
                if ratio < 4.5 {
                    failures.push(format!("{}: {names} is {ratio:.2}", scheme.name));
                }
            };
            for (text, color) in [
                ("text", p.text),
                ("soft", p.soft),
                ("muted", p.muted),
                ("accent", p.accent),
                ("green", p.green),
                ("amber", p.amber),
                ("red", p.red),
                ("magenta", p.magenta),
                ("cyan", p.cyan),
            ] {
                for (surface, background) in [
                    ("background", p.background),
                    ("rail", p.rail),
                    ("panel", p.panel),
                    ("hover", p.hover),
                    ("selected", p.selected),
                ] {
                    check(&format!("{text} on {surface}"), color, background);
                }
            }
            check("red on error", p.red, p.error_bg);
            check("primary button text", p.primary_fg, p.primary);
        }
        assert!(failures.is_empty(), "{failures:#?}");
    }

    #[test]
    fn custom_project_icons_override_category_symbols_and_initials() {
        assert_eq!(
            project_icon("Portal", "Web", " 🧑‍💻 "),
            ProjectIcon::Text("🧑‍💻".into())
        );
        assert_eq!(
            project_icon("Portal", " WEB ", "  "),
            ProjectIcon::Symbol(Glyph::Globe)
        );
        assert_eq!(
            project_icon("  éclair", "Personal", ""),
            ProjectIcon::Text("É".into())
        );
        assert_eq!(
            project_icon("", "", ""),
            ProjectIcon::Symbol(Glyph::FolderCode)
        );
    }
}
