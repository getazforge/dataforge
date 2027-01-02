//! The dialog that asks whether to trust a certificate that was refused, for one data source.

use df_driver_api::{ConnectionConfig, ServerCertificate};
use gpui_kit::component::button::Button;
use gpui_kit::component::dialog::Confirm;
use gpui_kit::component::input::InputState;
use gpui_kit::component::{WindowExt, h_flex, v_flex};
use gpui_kit::*;

use crate::dialog::{DialogBody, open_dialog};
use crate::form_layout::{line, row};
use crate::visible::visible;

/// A fingerprint takes two lines.
const WIDTH: Pixels = px(620.);

/// Asks about the `certificate` that `server` presented. `answer` runs once, with whether
/// to trust it. It is dropped without running if the window closes first.
pub fn ask(
    server: &ConnectionConfig,
    certificate: &ServerCertificate,
    answer: impl FnOnce(bool, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let cancel = cx.focus_handle();
    let view = cx.new(|_| CertificateView {
        source: server.name.clone(),
        host: format!("{}:{}", server.host, server.port),
        certificate: certificate.clone(),
        cancel: cancel.clone(),
    });
    let dialog = open_dialog("Trust this certificate?".into(), &view, window, cx);
    cancel.focus(window, cx);
    let mut answer = Some(answer);
    // Ends with the view.
    window
        .subscribe(&view, cx, move |_, answered: &Answered, window, cx| {
            // A second Escape can come while the dialog fades out.
            if let Some(answer) = answer.take() {
                window.close_dialog_by_id(dialog, cx);
                answer(answered.0, window, cx);
            }
        })
        .detach();
}

/// Whether to trust it.
struct Answered(bool);

struct CertificateView {
    source: String,
    host: String,
    certificate: ServerCertificate,
    /// The button that Enter presses, unless another is chosen.
    cancel: FocusHandle,
}

impl EventEmitter<Answered> for CertificateView {}

impl DialogBody for CertificateView {
    fn first_input(&self) -> Option<&Entity<InputState>> {
        None
    }

    fn allows_close(&mut self, cx: &mut Context<Self>) -> bool {
        cx.emit(Answered(false));
        true
    }

    fn width() -> Option<Pixels> {
        Some(WIDTH)
    }
}

impl Render for CertificateView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let certificate = &self.certificate;
        let rows = [
            ("certificate-source", "Data source", &self.source),
            ("certificate-host", "Host", &self.host),
            ("certificate-reason", "Refused because", &certificate.reason),
            (
                "certificate-fingerprint",
                "SHA-256",
                &certificate.fingerprint,
            ),
            ("certificate-subject", "Subject", &certificate.subject),
            ("certificate-issuer", "Issuer", &certificate.issuer),
            ("certificate-from", "Valid from", &certificate.not_before),
            ("certificate-to", "Valid to", &certificate.not_after),
        ];
        let rows = rows.map(|(id, label, text)| {
            let text = visible(text).into_owned().into();
            row(label).child(line(id, text).flex_1().min_w_0())
        });
        v_flex()
            .gap_3()
            .child(v_flex().gap_1().text_sm().children(rows))
            .child(
                h_flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        answer_button("certificate-cancel", "Cancel", false, cx)
                            .track_focus(&self.cancel),
                    )
                    .child(answer_button("certificate-trust", "Trust", true, cx)),
            )
    }
}

/// Gives `answer` by a click or, when it has the focus, by Enter, which a dialog takes from
/// its buttons.
fn answer_button(
    id: &'static str,
    label: &'static str,
    answer: bool,
    cx: &mut Context<CertificateView>,
) -> Button {
    Button::new(id)
        .label(label)
        .on_click(cx.listener(move |_, _, _, cx| cx.emit(Answered(answer))))
        .on_action(cx.listener(move |_, _: &Confirm, _, cx| cx.emit(Answered(answer))))
}

#[cfg(test)]
pub(crate) mod tests;
