//! Testing the data source shown, and trusting the server it finds: the bastion by its key,
//! the database by its certificate.

use df_core::CoreError;
use df_core::connection::is_same_server;
use df_core::connection_form::SourceId;
use df_driver_api::{ConnectionConfig, ServerCertificate};
use gpui_kit::*;

use super::DataSourcesPanel;
use super::connection_test::{self, Request, Test, Tested};
use crate::certificate_prompt;

impl DataSourcesPanel {
    /// Connects with what the form says, applied or not, and shows how it went.
    pub(super) fn start_test(
        &mut self,
        tested: Tested,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(request) = self.selected.and_then(|id| self.request(id)) else {
            return;
        };
        self.failure = None;
        let server = request.saved.profile.config.clone();
        let result = connection_test::start(request, tested);
        let task = cx.spawn_in(window, async move |this, cx| {
            let result = result.await;
            // An edit drops this task, so what it says is of the data source shown.
            let _ = this.update_in(cx, |this, window, cx| {
                if let Ok(Err(CoreError::Driver(error))) = &result
                    && let Some(certificate) = &error.refused_certificate
                {
                    this.ask_to_trust(tested, server, certificate, window, cx);
                }
                this.test = Some(match result {
                    Ok(result) => Test::of(tested, result),
                    Err(_) => Test::Failed("The test stopped".into()),
                });
                cx.notify();
            });
        });
        self.test = Some(Test::Running(tested, task));
        cx.notify();
    }

    pub(super) fn stop_test(&mut self, cx: &mut Context<Self>) {
        self.test = None;
        cx.notify();
    }

    pub(super) fn request(&self, id: SourceId) -> Option<Request> {
        let session = self.session.as_ref().ok()?;
        let saved = session.editor.get(id)?.clone();
        let typed = session.typed_secrets.iter();
        let mut copies = session.copies.iter();
        let original = copies.find_map(|(copy, original)| (*copy == id).then_some(original));
        Some(Request {
            typed: typed
                .filter(|(other, ..)| *other == id)
                .map(|(_, kind, secret)| (*kind, secret.clone()))
                .collect(),
            secrets_of: original.unwrap_or(&saved).clone(),
            saved,
            store: session.store.clone(),
        })
    }

    /// Keeps the bastion's key, then tries the same again.
    pub(super) fn trust_host(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Test::UnknownHost(tested, key)) = self.test.take() else {
            return;
        };
        match key.accept() {
            Ok(()) => self.start_test(tested, window, cx),
            Err(error) => self.test = Some(Test::Failed(error.to_string().into())),
        }
        cx.notify();
    }

    /// Asks about the `certificate` that `server` presented. Once trusted it is part of the
    /// form, to be applied as the rest, and the same test runs again.
    fn ask_to_trust(
        &mut self,
        tested: Tested,
        server: ConnectionConfig,
        certificate: &ServerCertificate,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (panel, shown) = (cx.weak_entity(), self.selected);
        let (asked_for, pem) = (server.clone(), certificate.pem.clone());
        let answer = move |trust: bool, window: &mut Window, cx: &mut App| {
            if !trust {
                return;
            }
            // The window may be gone, or show something else by now.
            let _ = panel.update(cx, |panel, cx| {
                let config = panel.shown_source().map(|saved| &saved.profile.config);
                let same = config.is_some_and(|config| is_same_server(config, &asked_for));
                if panel.selected == shown && same {
                    panel.set_trusted_certificate(Some(pem), cx);
                    panel.start_test(tested, window, cx);
                }
            });
        };
        certificate_prompt::ask(&server, certificate, answer, window, cx);
    }

    /// `None` goes back to the checks of the SSL mode.
    pub(super) fn set_trusted_certificate(&mut self, pem: Option<String>, cx: &mut Context<Self>) {
        self.edit(|saved| saved.profile.config.trusted_certificate = pem);
        cx.notify();
    }

    /// Takes a certificate the user trusted while connecting, which is saved.
    pub fn certificate_written(&mut self, name: &str, pem: &str, cx: &mut Context<Self>) {
        if let Ok(session) = &mut self.session {
            session.editor.certificate_written(name, pem);
            cx.notify();
        }
    }
}
