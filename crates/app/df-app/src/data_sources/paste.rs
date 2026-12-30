//! A connection URI pasted into Host or URL fills the whole form.

use df_core::connection_form::PastedUrl;
use gpui_kit::*;

use super::DataSourcesPanel;
use super::form::{Field, take_address};

impl DataSourcesPanel {
    /// Takes the paste when it is a URI, which then never gets into the field: it
    /// may carry a password. A URI that cannot be read changes nothing.
    pub(super) fn pasted_address(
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
            take_address(config, &fields);
            config.ssl_mode = ssl_mode;
        });
        self.show_address(window, cx);
        self.show_url(window, cx);
        // Without one in the URI, the one there is stays.
        if let Some(password) = password {
            self.typed_password(&password);
            self.inputs.get(Field::Password).update(cx, |input, cx| {
                input.set_value(password.to_string(), window, cx);
            });
        }
    }
}
