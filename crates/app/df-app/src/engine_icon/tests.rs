use df_driver_api::Engine;
use gpui_kit::component::{ActiveTheme, Theme, ThemeMode};
use gpui_kit::{AssetSource, Hsla, Rgba, TestAppContext};

use super::{color, path};
use crate::icons::IconAssets;
use crate::theme;

const ENGINES: [Engine; 7] = [
    Engine::Postgres,
    Engine::MySql,
    Engine::MariaDb,
    Engine::Sqlite,
    Engine::SqlServer,
    Engine::MongoDb,
    Engine::Redis,
];

/// What WCAG asks of a graphic against what is behind it.
const LEAST_CONTRAST: f32 = 3.;

fn luminance(color: Hsla) -> f32 {
    let color = Rgba::from(color);
    let linear = |part: f32| {
        if part <= 0.04045 {
            part / 12.92
        } else {
            ((part + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
}

fn contrast(a: Hsla, b: Hsla) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

#[test]
fn every_engine_has_its_logo_bundled() {
    let listed = IconAssets.list("engines/").expect("the assets are listed");
    for engine in ENGINES {
        let logo = IconAssets.load(path(engine)).expect("the assets load");
        assert!(logo.is_some(), "{engine}");
        assert!(listed.iter().any(|logo| logo == path(engine)), "{engine}");
    }
    assert_eq!(listed.len(), ENGINES.len());
}

#[gpui_kit::test]
fn every_logo_stands_out_in_both_themes(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| {
        theme::init(None, cx);
        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            Theme::change(mode, None, cx);
            let theme = cx.theme();
            for behind in [theme.background, theme.popover] {
                for engine in ENGINES {
                    let contrast = contrast(color(engine, cx), behind);
                    assert!(contrast >= LEAST_CONTRAST, "{engine}, {mode:?}: {contrast}");
                }
            }
        }
    });
}
