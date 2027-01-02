//! The form of a data source: its name and colour, and one section of its fields at a time.

use df_core::connection::{Exposure, SavedProfile, SecretKind, certificate_fingerprint};
use df_driver_api::Engine;
use gpui_kit::assets::IconName;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::Input;
use gpui_kit::component::select::Select;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{ActiveTheme, Disableable, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::choices::{Section, has_read_only, takes_root_cert};
use super::connection_test::Tested;
use super::form::{Field, has_url};
use super::{Choice, DataSourcesPanel};
use crate::engine_icon::engine_icon;
use crate::exposure_mark;
use crate::form_layout::{PAGE_WIDTH, check_row, group, line, row};
use crate::icons::icon_button;

const PORT_WIDTH: Pixels = px(80.);
const CHOICE_WIDTH: Pixels = px(180.);
const STORAGE_WIDTH: Pixels = px(120.);
/// How a secret is kept.
const SAVE: &str = "Save";
const AUTHENTICATION: &str = "Authentication";

impl DataSourcesPanel {
    pub(super) fn form(&self, saved: &SavedProfile, cx: &mut Context<Self>) -> AnyElement {
        let engine = saved.profile.config.engine;
        let error = self.name_error.clone();
        let error = error.map(|error| error_row("source-name-error", error, cx));
        let ddl = saved.profile.ddl.as_ref();
        let fields = match self.section {
            _ if ddl.is_some() => ddl.map_or_else(Vec::new, |ddl| {
                let mut rows = self.ddl_rows(ddl, cx);
                rows.push(self.environment_row(self.shown_label(), cx));
                rows
            }),
            Section::General => self.general(saved, cx),
            Section::Ssh => self.ssh(saved, cx),
            Section::Ssl => self.ssl(saved, cx),
            Section::Options => self.options(saved, cx),
            Section::Properties => self.properties(saved, cx),
        };
        let colors = self.colors(self.shown_label(), cx);
        v_flex()
            .child(
                v_flex()
                    .gap_1()
                    .px_3()
                    .py_2()
                    .max_w(PAGE_WIDTH)
                    .child(self.labelled(Field::Name, engine, false, cx).child(colors))
                    .children(error),
            )
            .children(ddl.is_none().then(|| self.tabs(engine, cx)))
            .child(v_flex().gap_2().p_3().max_w(PAGE_WIDTH).children(fields))
            .into_any_element()
    }

    fn tabs(&self, engine: Engine, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let sections = Section::of(engine);
        let selected = sections.iter().position(|section| *section == self.section);
        TabBar::new("source-sections")
            .underline()
            .small()
            .px_3()
            .children(sections.iter().map(|section| {
                Tab::new()
                    .aria_label(section.name())
                    .child(div().id(section.id()).test_support().child(section.name()))
            }))
            .selected_index(selected.unwrap_or(0))
            .suffix(
                h_flex()
                    .gap_1p5()
                    // As the tabs' names, which leave room for the line under them.
                    .pb_1()
                    .text_color(cx.theme().muted_foreground)
                    .child(engine_icon(engine, cx))
                    .child(line("source-engine", engine.to_string().into())),
            )
            .on_click(cx.listener(move |this, &ix: &usize, _, cx| {
                if let Some(section) = sections.get(ix) {
                    this.section = *section;
                    cx.notify();
                }
            }))
    }

    fn general(&self, saved: &SavedProfile, cx: &mut Context<Self>) -> Vec<Div> {
        let config = &saved.profile.config;
        let engine = config.engine;
        if engine == Engine::Sqlite {
            return vec![self.labelled(Field::Database, engine, false, cx)];
        }
        let error =
            |id, error: Option<SharedString>, cx: &App| error.map(|error| error_row(id, error, cx));
        let mut rows = vec![self.address(Field::Host, Field::Port, engine, false, cx)];
        rows.extend(error("source-host-error", self.host_error.clone(), cx));
        rows.push(self.labelled(Field::User, engine, false, cx));
        rows.extend(self.secret(SecretKind::Password, engine, false, cx));
        rows.push(self.labelled(Field::Database, engine, false, cx));
        if has_url(config) {
            rows.push(self.labelled(Field::Url, engine, false, cx));
            rows.extend(error("source-url-error", self.url_error.clone(), cx));
        }
        rows
    }

    /// Where a secret is typed and how it is kept, with what is missing.
    fn secret(
        &self,
        kind: SecretKind,
        engine: Engine,
        disabled: bool,
        cx: &mut Context<Self>,
    ) -> Vec<Div> {
        let (id, error, state) = match kind {
            SecretKind::Password => ("source-storage", "source-password-error", &self.storage),
            _ => (
                "source-ssh-storage",
                "source-ssh-secret-error",
                &self.ssh_storage,
            ),
        };
        let field = Field::of_secret(kind);
        let storage = choice(id, state, SAVE, disabled).w(STORAGE_WIDTH);
        let mut rows = vec![
            self.labelled(field, engine, disabled, cx)
                .child(SAVE)
                .child(storage),
        ];
        if self.lacks_secret(kind) {
            let missing = format!("{} required", field.label(engine));
            rows.push(error_row(error, missing.into(), cx));
        }
        rows
    }

    fn ssh(&self, saved: &SavedProfile, cx: &mut Context<Self>) -> Vec<Div> {
        let engine = saved.profile.config.engine;
        let on = saved.profile.ssh.is_some();
        let toggle = Checkbox::new("source-use-ssh")
            .label("Use SSH tunnel")
            .checked(on)
            .on_click(cx.listener(|this, &on, window, cx| this.use_ssh(on, window, cx)));
        let auth = choice("source-ssh-auth", &self.ssh_auth, AUTHENTICATION, !on);
        let secret = self.ssh_secret_kind(cx);
        let mut rows = vec![
            check_row(toggle),
            self.address(Field::SshHost, Field::SshPort, engine, !on, cx),
            self.labelled(Field::SshUser, engine, !on, cx),
            row(AUTHENTICATION)
                .when(!on, |this| this.text_color(cx.theme().muted_foreground))
                .child(auth.w(CHOICE_WIDTH)),
        ];
        if secret == Some(SecretKind::SshPassphrase) {
            rows.push(self.labelled(Field::SshKey, engine, !on, cx));
        }
        if let Some(kind) = secret {
            rows.extend(self.secret(kind, engine, !on, cx));
        }
        let test = self
            .test_button(Tested::Tunnel, cx)
            .disabled(!on || self.is_testing());
        rows.push(row("").child(test));
        rows
    }

    fn ssl(&self, saved: &SavedProfile, cx: &mut Context<Self>) -> Vec<Div> {
        let config = &saved.profile.config;
        let exposure = Exposure::of(&saved.profile);
        let mode = row("Mode")
            .child(choice("source-ssl-mode", &self.ssl_mode, "Mode", false).w(CHOICE_WIDTH))
            .children(exposure.map(|exposure| exposure_mark::named_mark(exposure, cx)));
        let checked = takes_root_cert(&config.ssl_mode);
        let root_cert = self.labelled(Field::RootCert, config.engine, !checked, cx);
        let trusted = config.trusted_certificate.as_deref();
        let trusted = trusted.map(|pem| trusted_row(pem, cx));
        [mode, root_cert].into_iter().chain(trusted).collect()
    }

    fn options(&self, saved: &SavedProfile, cx: &mut Context<Self>) -> Vec<Div> {
        let config = &saved.profile.config;
        let read_only = Checkbox::new("source-read-only")
            .label("Read-only")
            .checked(config.read_only)
            .on_click(cx.listener(|this, &on, _, cx| this.set_read_only(on, cx)));
        let history = Checkbox::new("source-history")
            .label("Query history")
            .checked(!self.shown_label().no_history)
            .on_click(cx.listener(|this, &on: &bool, _, cx| {
                this.set_label(|label| label.no_history = !on, cx);
            }));
        // The other drivers give the server no name.
        let application_name = (config.engine == Engine::Postgres)
            .then(|| self.labelled(Field::ApplicationName, config.engine, false, cx));
        let access =
            df_core::ai::supports(&saved.profile).then(|| self.ai_access_row(saved.ai_access, cx));
        let connection = has_read_only(config.engine).then(|| {
            group("Connection", cx)
                .child(check_row(read_only))
                .children(application_name)
        });
        let safety = group("Safety", cx)
            .child(self.environment_row(self.shown_label(), cx))
            .children(access);
        let console = group("Console", cx).child(check_row(history));
        connection
            .into_iter()
            .chain([safety, console])
            .map(|group| group.pb_2())
            .collect()
    }

    pub(super) fn labelled(
        &self,
        field: Field,
        engine: Engine,
        disabled: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        row(field.label(engine))
            .when(disabled, |this| {
                this.text_color(cx.theme().muted_foreground)
            })
            .child(self.input(field, engine, disabled, cx).flex_1().min_w_0())
    }

    /// A host with its short port beside it.
    fn address(
        &self,
        host: Field,
        port: Field,
        engine: Engine,
        disabled: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        self.labelled(host, engine, disabled, cx)
            .child(port.label(engine))
            .child(self.input(port, engine, disabled, cx).w(PORT_WIDTH))
    }

    fn input(
        &self,
        field: Field,
        engine: Engine,
        disabled: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + Styled + use<> {
        let mut input = Input::new(self.inputs.get(field))
            .small()
            .aria_label(field.label(engine))
            .disabled(disabled);
        if field.is_file(engine) {
            let id = SharedString::from(format!("{}-browse", field.id()));
            input = input.suffix(
                icon_button(id, IconName::FolderOpen, "Browse")
                    .xsmall()
                    .disabled(disabled)
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.browse(field, window, cx)),
                    ),
            );
        }
        if matches!(field, Field::Host | Field::Url) {
            let panel = cx.weak_entity();
            input = input.on_paste(move |clipboard, window, cx| {
                // The form is gone with its panel.
                panel
                    .update(cx, |panel, cx| panel.pasted_address(clipboard, window, cx))
                    .unwrap_or(false)
            });
        }
        div().id(field.id()).test_support().child(input)
    }
}

fn error_row(id: &'static str, error: SharedString, cx: &App) -> Div {
    row("").child(line(id, error).text_color(cx.theme().danger))
}

/// The one certificate the server is held to, by its fingerprint.
fn trusted_row(pem: &str, cx: &mut Context<DataSourcesPanel>) -> Div {
    let shown = certificate_fingerprint(pem).unwrap_or_else(|| "Unreadable".to_owned());
    row("Trusted certificate")
        .child(
            line("source-trusted-certificate", shown.into())
                .flex_1()
                .min_w_0(),
        )
        .child(
            icon_button("source-untrust", IconName::Close, "Remove")
                .xsmall()
                .on_click(cx.listener(|this, _, _, cx| this.set_trusted_certificate(None, cx))),
        )
}

fn choice(id: &'static str, state: &Choice, label: &'static str, disabled: bool) -> Div {
    let select = Select::new(state)
        .small()
        .accessibility_label(label)
        .disabled(disabled);
    div().child(div().id(id).test_support().child(select))
}
