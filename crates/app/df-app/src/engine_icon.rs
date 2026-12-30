//! Each database engine's logo, which names the engine wherever the app shows one. Where
//! the files come from is in `assets/engines/ENGINE-ICONS.md`.

#[cfg(test)]
mod tests;

use df_driver_api::Engine;
use gpui_kit::component::{ActiveTheme, Icon, Sizable};
use gpui_kit::*;

const SIZE: Pixels = px(16.);
/// Where an engine is one of a few large rows to choose from.
pub const LARGE: Pixels = px(32.);

macro_rules! logo_file {
    ($name:literal) => {
        (
            concat!("engines/", $name),
            include_bytes!(concat!("../assets/engines/", $name)),
        )
    };
}

/// The files, by the path they are drawn from.
pub const LOGOS: [(&str, &[u8]); 7] = [
    logo_file!("postgresql.svg"),
    logo_file!("mysql.svg"),
    logo_file!("mariadb.svg"),
    logo_file!("sqlite.svg"),
    logo_file!("sqlserver.svg"),
    logo_file!("mongodb.svg"),
    logo_file!("redis.svg"),
];

/// The engine's logo, for a tree, a tab, a list or a bar.
pub fn engine_icon(engine: Engine, cx: &App) -> Icon {
    Icon::default()
        .path(path(engine))
        .with_size(SIZE)
        .text_color(color(engine, cx))
}

pub fn large_engine_icon(engine: Engine, cx: &App) -> Icon {
    engine_icon(engine, cx).with_size(LARGE)
}

fn path(engine: Engine) -> &'static str {
    match engine {
        Engine::Postgres => "engines/postgresql.svg",
        Engine::MySql => "engines/mysql.svg",
        Engine::MariaDb => "engines/mariadb.svg",
        Engine::Sqlite => "engines/sqlite.svg",
        Engine::SqlServer => "engines/sqlserver.svg",
        Engine::MongoDb => "engines/mongodb.svg",
        Engine::Redis => "engines/redis.svg",
    }
}

/// The brand's colour, or a lighter tint of it where it is too dark for the dark theme.
fn color(engine: Engine, cx: &App) -> Hsla {
    let (brand, on_dark) = match engine {
        Engine::Postgres => (0x4169e1, 0x7c98ec),
        Engine::MySql => (0x4479a1, 0x6fa0c4),
        Engine::MariaDb => (0x003545, 0x4fa6bf),
        Engine::Sqlite => (0x003b57, 0x4fa3d1),
        Engine::MongoDb => (0x47a248, 0x47a248),
        Engine::Redis => (0xff4438, 0xff4438),
        // The glyph is ours, so it has no brand's colour.
        Engine::SqlServer => return cx.theme().muted_foreground,
    };
    rgb(if cx.theme().is_dark() { on_dark } else { brand }).into()
}
