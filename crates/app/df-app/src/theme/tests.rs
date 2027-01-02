use df_core::Settings;
use df_core::settings::{Density, ThemeChoice};
use gpui_kit::component::ActiveTheme;
use gpui_kit::{Hsla, Rgba, TestAppContext, px};

use super::{DARK, LIGHT, THEMES, init, row_height};
use crate::grid::TINT;
use crate::preferences;
use crate::workspace::tests::Folder;

fn start(folder: &Folder, cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| init(Some(&folder.0), cx));
}

fn shown(cx: &mut TestAppContext) -> String {
    cx.update(|cx| cx.theme().theme_name().to_string())
}

fn choose(theme: ThemeChoice, cx: &mut TestAppContext) {
    let changed = Settings {
        theme,
        ..Settings::default()
    };
    cx.update(|cx| preferences::save(changed, cx))
        .expect("the choice is saved");
}

#[gpui_kit::test]
fn a_chosen_theme_shows_at_once_and_at_the_next_start(cx: &mut TestAppContext) {
    let folder = Folder::new("theme-chosen");
    start(&folder, cx);

    for (theme, name) in [(ThemeChoice::Dark, DARK), (ThemeChoice::Light, LIGHT)] {
        choose(theme, cx);
        assert_eq!(shown(cx), name);
        cx.update(|cx| preferences::init(None, cx));
        cx.update(|cx| preferences::init(Some(&folder.0), cx));
        assert_eq!(shown(cx), name);
    }
}

#[gpui_kit::test]
fn the_fonts_and_the_density_are_those_of_the_settings(cx: &mut TestAppContext) {
    let folder = Folder::new("theme-fonts");
    start(&folder, cx);
    let default = cx.update(|cx| cx.theme().font_family.clone());

    cx.update(|cx| {
        assert_eq!(cx.theme().font_size, px(14.));
        assert_eq!(cx.theme().mono_font_size, px(13.));
        assert_eq!(row_height(px(22.), cx), px(22.));
        let changed = Settings {
            ui_font: "Some Font".into(),
            ui_font_size: 21,
            editor_font: "Some Mono".into(),
            editor_font_size: 16,
            density: Density::Compact,
            ..Settings::default()
        };
        preferences::set(changed, cx);
        assert_eq!(cx.theme().font_family, "Some Font");
        assert_eq!(cx.theme().font_size, px(21.));
        assert_eq!(cx.theme().mono_font_family, "Some Mono");
        assert_eq!(cx.theme().mono_font_size, px(16.));
        assert_eq!(row_height(px(22.), cx), px(27.));

        preferences::set(Settings::default(), cx);
        assert_eq!(cx.theme().font_family, default);
    });
}

/// The contrast of two opaque colours, from 1 to 21, as WCAG 2 defines it.
fn contrast(one: Hsla, other: Hsla) -> f32 {
    let luminance = |color: Hsla| {
        let Rgba { r, g, b, .. } = color.to_rgb();
        let [r, g, b] = [r, g, b].map(|part| match part <= 0.04045 {
            true => part / 12.92,
            false => ((part + 0.055) / 1.055).powf(2.4),
        });
        0.2126 * r + 0.7152 * g + 0.0722 * b
    };
    let (one, other) = (luminance(one), luminance(other));
    (one.max(other) + 0.05) / (one.min(other) + 0.05)
}

/// The colours of the editor's text that are too close to its background.
fn low_syntax() -> Vec<String> {
    let file: serde_json::Value = serde_json::from_str(THEMES).expect("the file is JSON");
    let mut low = Vec::new();
    for theme in file["themes"].as_array().expect("a list of themes") {
        let highlight = &theme["highlight"];
        let color = |value: &serde_json::Value| -> Hsla {
            let hex = value.as_str().expect("a colour");
            Rgba::try_from(hex).expect("a colour").into()
        };
        let behind = color(&highlight["editor.background"]);
        let syntax = highlight["syntax"].as_object().expect("the syntax");
        let mut text: Vec<_> = syntax
            .iter()
            .map(|(name, style)| (name.as_str(), color(&style["color"])))
            .collect();
        for name in ["editor.foreground", "editor.line_number"] {
            text.push((name, color(&highlight[name])));
        }
        for (name, color) in text {
            let contrast = contrast(color, behind);
            if contrast < 4.5 {
                low.push(format!("{}: {name}: {contrast:.2}", theme["name"]));
            }
        }
    }
    low
}

#[gpui_kit::test]
fn every_text_meets_wcag_aa_in_both_themes(cx: &mut TestAppContext) {
    let folder = Folder::new("theme-contrast");
    start(&folder, cx);
    let mut low = low_syntax();

    for choice in [ThemeChoice::Dark, ThemeChoice::Light] {
        choose(choice, cx);
        cx.update(|cx| {
            let theme = cx.theme();
            let behind = [
                ("background", theme.background),
                ("even row", theme.table_even),
                ("table head", theme.table_head),
                ("hovered row", theme.table_hover),
                ("popover", theme.popover),
                ("title bar", theme.title_bar),
                ("status bar", theme.status_bar),
            ];
            let text = [
                ("text", theme.foreground),
                ("muted text and NULL", theme.muted_foreground),
                ("table head", theme.table_head_foreground),
                ("tab", theme.tab_foreground),
                ("error", theme.danger),
                ("warning", theme.warning),
                ("success", theme.success),
                ("info", theme.info),
                ("link", theme.link),
            ];
            let mut pairs: Vec<_> = behind
                .iter()
                .flat_map(|behind| text.iter().map(move |text| (*text, *behind)))
                .collect();
            for (name, text, behind) in [
                ("primary", theme.primary_foreground, theme.primary),
                ("danger", theme.danger_foreground, theme.danger),
                ("secondary", theme.secondary_foreground, theme.secondary),
                ("accent", theme.accent_foreground, theme.accent),
            ] {
                pairs.push(((name, text), (name, behind)));
            }
            pairs.push((
                ("muted text", theme.muted_foreground),
                ("secondary", theme.secondary),
            ));
            // The tints of the grid: a selected cell's is over its text, the others under it.
            for surface in [theme.background, theme.table_even, theme.table_hover] {
                for (text, color) in [("text", theme.foreground), ("NULL", theme.muted_foreground)]
                {
                    let selected = surface.blend(theme.table_active);
                    let edited = surface.blend(theme.warning.opacity(TINT));
                    for (tint, color, surface) in [
                        ("selected cell", color.blend(theme.table_active), selected),
                        ("selected range", color, selected),
                        ("edited cell", color, edited),
                    ] {
                        pairs.push(((text, color), (tint, surface)));
                    }
                }
            }
            for ((text, color), (behind, surface)) in pairs {
                let contrast = contrast(color, surface);
                if contrast < 4.5 {
                    low.push(format!("{choice:?}: {text} on {behind}: {contrast:.2}"));
                }
            }
        });
    }

    assert!(low.is_empty(), "{low:#?}");
}
