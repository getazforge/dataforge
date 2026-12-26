//! The General fields of a data source: their inputs, and what typing in one does to
//! the configuration.

use df_core::connection_form::{ConnectionFields, ConnectionForm};
use df_driver_api::{ConnectionConfig, Engine};
use gpui_kit::component::input::InputState;
use gpui_kit::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Name,
    Host,
    Port,
    Database,
    User,
    /// Shows nothing saved: what is typed replaces the saved password.
    Password,
}

impl Field {
    pub const ALL: [Self; 6] = [
        Self::Name,
        Self::Host,
        Self::Port,
        Self::Database,
        Self::User,
        Self::Password,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::Name => "source-name",
            Self::Host => "source-host",
            Self::Port => "source-port",
            Self::Database => "source-database",
            Self::User => "source-user",
            Self::Password => "source-password",
        }
    }

    /// `None` for a field the engine has no use for. SQLite's database is its file.
    pub fn label(self, engine: Engine) -> Option<&'static str> {
        let file = engine == Engine::Sqlite;
        match self {
            Self::Name => Some("Name"),
            Self::Database if file => Some("File"),
            Self::Database => Some("Database"),
            Self::Host => (!file).then_some("Host"),
            Self::Port => (!file).then_some("Port"),
            Self::User => (!file).then_some("User"),
            Self::Password => (!file).then_some("Password"),
        }
    }

    /// What the field shows of `config`.
    pub fn text(self, config: &ConnectionConfig) -> String {
        match self {
            Self::Name => config.name.clone(),
            Self::Host => config.host.clone(),
            // No port is none to show.
            Self::Port if config.port == 0 => String::new(),
            Self::Port => config.port.to_string(),
            Self::Database => config.database.clone(),
            Self::User => config.user.clone().unwrap_or_default(),
            Self::Password => String::new(),
        }
    }
}

/// One input for each of [`Field::ALL`], in that order.
pub struct Inputs([Entity<InputState>; 6]);

impl Inputs {
    pub fn new(window: &mut Window, cx: &mut App) -> Self {
        Self(Field::ALL.map(|field| {
            cx.new(|cx| {
                let input = InputState::new(window, cx);
                match field {
                    Field::Port => {
                        input.validate(|text, _| text.is_empty() || text.parse::<u16>().is_ok())
                    }
                    Field::Password => input.masked(true),
                    _ => input,
                }
            })
        }))
    }

    pub fn get(&self, field: Field) -> &Entity<InputState> {
        &self.0[field as usize]
    }

    /// Fills every input from `config`, or empties them. This is no typing: the
    /// inputs report no change.
    pub fn show(&self, config: Option<&ConnectionConfig>, window: &mut Window, cx: &mut App) {
        for field in Field::ALL {
            let text = config.map(|config| field.text(config)).unwrap_or_default();
            self.get(field)
                .update(cx, |input, cx| input.set_value(text, window, cx));
        }
    }
}

/// Puts `text`, as typed in `field`, into `config`. The name and the password are not
/// set here: the editor renames, refusing a name that is taken, and keeps passwords.
pub fn set_field(config: &mut ConnectionConfig, field: Field, text: &str) {
    let mut form = ConnectionForm::from_fields(ConnectionFields {
        engine: config.engine,
        host: config.host.clone(),
        port: config.port,
        database: config.database.clone(),
        user: config.user.clone(),
        path: String::new(),
    });
    match field {
        Field::Name | Field::Password => {}
        Field::Host => form.set_host(text),
        // The input takes nothing but a port, so only an empty one does not parse.
        Field::Port => form.set_port(text.parse().unwrap_or(0)),
        Field::Database => form.set_database(text),
        Field::User => form.set_user(text),
    }
    let fields = form.fields();
    config.host.clone_from(&fields.host);
    config.port = fields.port;
    config.database.clone_from(&fields.database);
    config.user.clone_from(&fields.user);
}
