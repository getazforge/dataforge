/// What the settings page shows of one setting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Setting {
    /// Its name in the settings file.
    pub key: &'static str,
    pub label: &'static str,
    pub page: &'static str,
    pub default: bool,
}

pub(super) const OPEN_RESULTS_IN_NEW_TAB: Setting = Setting {
    key: "open_results_in_new_tab",
    label: "Open results in new tabs",
    page: "Query execution",
    default: false,
};

static SETTINGS: [Setting; 1] = [OPEN_RESULTS_IN_NEW_TAB];

/// Every setting.
pub fn settings() -> &'static [Setting] {
    &SETTINGS
}
