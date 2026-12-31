//! The page of AI access: what each data source allows an assistant, and the setting an
//! assistant's client needs to start `dataforge-mcp`.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use df_core::connection::{ProfileStore, SavedProfile};
use gpui_kit::component::button::Button;
use gpui_kit::component::{ActiveTheme, Sizable, h_flex};
use gpui_kit::*;
use serde_json::json;

use super::{AI_ACCESS, SettingsPanel};
use crate::appimage;
use crate::data_sources::ai_access_name;
use crate::engine_icon::engine_icon;
use crate::form_layout::{group, line, row};

pub(super) struct AiSources {
    /// `None` without a configuration folder, where there is no data source either.
    store: Option<Arc<ProfileStore>>,
    /// The data sources an assistant could be given, or why they cannot be read.
    sources: Result<Vec<SavedProfile>, SharedString>,
    /// Whether the configuration is on the clipboard, or why it could not be written.
    copied: Option<Result<(), SharedString>>,
}

impl AiSources {
    pub fn new(store: Option<Arc<ProfileStore>>) -> Self {
        let mut sources = Self {
            store,
            sources: Ok(Vec::new()),
            copied: None,
        };
        sources.load();
        sources
    }

    /// Reads the data sources again: they are added and changed in a window of their own.
    pub fn load(&mut self) {
        self.copied = None;
        let Some(store) = &self.store else {
            return;
        };
        let supported = |saved: &SavedProfile| df_core::ai::supports(&saved.profile);
        self.sources = store
            .load_all()
            .map(|sources| sources.into_iter().filter(supported).collect())
            .map_err(|error| error.to_string().into());
    }
}

/// What an MCP client reads to start the server that is installed beside `app`, or inside
/// the AppImage `image` with it.
pub(super) fn client_configuration(app: &Path, image: Option<&Path>) -> Result<String, String> {
    let name = format!("dataforge-mcp{}", std::env::consts::EXE_SUFFIX);
    let server: PathBuf = app
        .with_file_name(&name)
        .canonicalize()
        .map_err(|error| match error.kind() {
            io::ErrorKind::NotFound => format!("{name} not found"),
            _ => error.to_string(),
        })?;
    let command = image.unwrap_or(&server);
    let command = command.to_str().ok_or("The path is not valid Unicode")?;
    let mut start = json!({ "command": command });
    if image.is_some() {
        start["args"] = json!([appimage::SERVER_ARGUMENT]);
    }
    let configuration = json!({ "mcpServers": { "dataforge": start } });
    serde_json::to_string_pretty(&configuration).map_err(|error| error.to_string())
}

impl SettingsPanel {
    fn copy_client_configuration(&mut self, cx: &mut Context<Self>) {
        let written = std::env::current_exe()
            .map_err(|error| error.to_string())
            .and_then(|app| client_configuration(&app, appimage::image_of(&app).as_deref()));
        self.ai_sources.copied = Some(match written {
            Ok(configuration) => {
                cx.write_to_clipboard(ClipboardItem::new_string(configuration));
                Ok(())
            }
            Err(error) => Err(error.into()),
        });
        cx.notify();
    }

    pub(super) fn ai_access_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (sources, unread) = match &self.ai_sources.sources {
            Ok(sources) => (sources.as_slice(), None),
            Err(error) => (&[][..], Some(error)),
        };
        let copied = self.ai_sources.copied.as_ref();
        let error = unread.or(copied.and_then(|copied| copied.as_ref().err()));
        let error =
            error.map(|error| line("settings-error", error.clone()).text_color(theme.danger));
        let none = (sources.is_empty() && unread.is_none()).then(|| {
            div()
                .text_color(theme.muted_foreground)
                .child("No data sources")
        });
        let rows = sources.iter().enumerate().map(|(position, saved)| {
            let config = &saved.profile.config;
            let access = ai_access_name(saved.ai_access);
            h_flex()
                .gap_1p5()
                .child(engine_icon(config.engine, cx))
                .child(
                    row(config.name.clone()).child(
                        div()
                            .id(("ai-source-access", position))
                            .test_support()
                            .role(Role::Label)
                            .aria_label(access)
                            .child(access),
                    ),
                )
        });
        let label = if copied.is_some_and(Result::is_ok) {
            "Copied"
        } else {
            "Copy configuration"
        };
        let copy = Button::new("ai-copy-configuration")
            .outline()
            .small()
            .label(label)
            .on_click(cx.listener(|this, _, _, cx| this.copy_client_configuration(cx)));
        group(AI_ACCESS, cx)
            .p_3()
            .children(rows)
            .children(none)
            .child(h_flex().child(copy))
            .children(error)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::client_configuration;

    #[test]
    fn the_configuration_names_the_server_beside_the_app() {
        let folder = std::env::temp_dir().join(format!("df-ai-page-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("the folder is made");
        let app = folder.join("df-app");
        assert_eq!(
            client_configuration(&app, None),
            Err(format!(
                "dataforge-mcp{} not found",
                std::env::consts::EXE_SUFFIX
            ))
        );

        let server = folder.join(format!("dataforge-mcp{}", std::env::consts::EXE_SUFFIX));
        std::fs::write(&server, []).expect("the file is written");
        let written = client_configuration(&app, None).expect("the server is there");
        let written: serde_json::Value = serde_json::from_str(&written).expect("it is JSON");
        let command = written["mcpServers"]["dataforge"]["command"].as_str();
        let server = server.canonicalize().expect("it exists");
        assert_eq!(command, server.to_str());

        let image = std::path::Path::new("DataForge.AppImage");
        let written = client_configuration(&app, Some(image)).expect("the server is there");
        let written: serde_json::Value = serde_json::from_str(&written).expect("it is JSON");
        assert_eq!(
            written["mcpServers"]["dataforge"],
            serde_json::json!({ "command": "DataForge.AppImage", "args": ["--mcp"] })
        );
        std::fs::remove_dir_all(folder).expect("the folder is removed");
    }
}
