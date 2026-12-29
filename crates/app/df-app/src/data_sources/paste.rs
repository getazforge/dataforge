//! A connection URI pasted into Host fills the whole form.

use df_core::connection_form::PastedUrl;
use df_driver_api::Engine;
use gpui_kit::*;

use super::DataSourcesPanel;
use super::form::Field;

impl DataSourcesPanel {
    /// Takes the paste when it is a URI, which then never gets into the Host field: it
    /// may carry a password. A URI that cannot be read changes nothing.
    pub(super) fn pasted_in_host(
        &mut self,
        clipboard: &ClipboardItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(pasted) = clipboard.text().and_then(|text| PastedUrl::read(&text)) else {
            return false;
        };
        match pasted {
            Ok(pasted) => self.fill(pasted, window, cx),
            Err(error) => {
                self.forget_outcome();
                self.failure = Some(error.to_string().into());
            }
        }
        cx.notify();
        true
    }

    fn fill(&mut self, pasted: PastedUrl, window: &mut Window, cx: &mut Context<Self>) {
        let PastedUrl {
            fields,
            password,
            ssl_mode,
        } = pasted;
        self.edit(|saved| {
            let config = &mut saved.profile.config;
            config.engine = fields.engine;
            config.host = fields.host;
            config.port = fields.port;
            config.user = fields.user;
            config.database = match fields.engine {
                Engine::Sqlite => fields.path,
                _ => fields.database,
            };
            config.ssl_mode = ssl_mode;
        });
        self.host_error = None;
        let Some(saved) = self.shown_source().cloned() else {
            return;
        };
        self.inputs.show_address(&saved.profile, window, cx);
        self.show_choices(&saved, window, cx);
        // Without one in the URI, the one there is stays.
        if let Some(password) = password {
            self.typed_password(&password);
            self.inputs.get(Field::Password).update(cx, |input, cx| {
                input.set_value(password.to_string(), window, cx);
            });
        }
    }
}
