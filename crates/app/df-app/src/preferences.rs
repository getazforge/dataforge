//! The settings as they are now, for the whole app. What shows them observes
//! [`Preferences`], so that a change is seen at once.

use std::path::Path;
use std::sync::LazyLock;

use df_core::{Settings, SettingsStore};
use gpui_kit::*;

use crate::theme;

const NO_FOLDER: &str = "No configuration folder: can't save";

pub struct Preferences {
    settings: Settings,
    /// Without a configuration folder nothing can be saved.
    store: Option<SettingsStore>,
}

impl Global for Preferences {}

/// Takes the saved settings, or the defaults when they cannot be read, and shows the app
/// as they say. A damaged file stays as it is.
pub fn init(config_dir: Option<&Path>, cx: &mut App) {
    let store = config_dir.map(SettingsStore::new);
    let loaded = store.as_ref().map(SettingsStore::load).transpose();
    let settings = loaded.unwrap_or_else(|error| {
        eprintln!("settings keep their defaults: {error}");
        None
    });
    cx.set_global(Preferences {
        settings: settings.unwrap_or_default(),
        store,
    });
    theme::apply(cx);
}

/// The settings now.
pub fn get(cx: &App) -> &Settings {
    static DEFAULTS: LazyLock<Settings> = LazyLock::new(Settings::default);

    // Without them, a view shown alone is drawn as a new user sees it.
    match cx.try_global::<Preferences>() {
        Some(preferences) => &preferences.settings,
        None => &DEFAULTS,
    }
}

/// Has the whole app follow `changed`, once it is saved; or says why it is not.
pub fn save(changed: Settings, cx: &mut App) -> Result<(), String> {
    let store = cx.global::<Preferences>().store.as_ref().ok_or(NO_FOLDER)?;
    store.save(&changed).map_err(|error| error.to_string())?;
    set(changed, cx);
    Ok(())
}

/// Has the whole app follow `changed`, saved or not.
pub(crate) fn set(changed: Settings, cx: &mut App) {
    cx.global_mut::<Preferences>().settings = changed;
    theme::apply(cx);
}
