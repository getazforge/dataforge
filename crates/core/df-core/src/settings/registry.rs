/// The results toolbar of each console, as a place to change a setting.
pub const RESULTS_TOOLBAR: &str = "results toolbar";

/// What the settings page shows of one setting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Setting {
    /// Its name in the settings file.
    pub key: &'static str,
    pub label: &'static str,
    pub page: &'static str,
    pub default: bool,
    /// Where else than its settings page it can be changed.
    pub also_in: &'static [&'static str],
}

pub(super) const OPEN_RESULTS_IN_NEW_TAB: Setting = Setting {
    key: "open_results_in_new_tab",
    label: "Open results in new tabs",
    page: "Query execution",
    default: false,
    also_in: &[RESULTS_TOOLBAR],
};

static SETTINGS: [Setting; 1] = [OPEN_RESULTS_IN_NEW_TAB];

/// Every setting.
pub fn settings() -> &'static [Setting] {
    &SETTINGS
}
