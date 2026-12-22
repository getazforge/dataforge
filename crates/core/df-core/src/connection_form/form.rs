use std::fmt;

use super::{ConnectionFields, UrlEngine, UrlError};

/// A connection form's fields and URL box, kept saying the same thing. The box is
/// empty when the engine has no connection URL.
pub struct ConnectionForm {
    fields: ConnectionFields,
    url: String,
}

impl fmt::Debug for ConnectionForm {
    // The URL box holds whatever was typed, which may include a password.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ConnectionForm")
            .field("fields", &self.fields)
            .finish_non_exhaustive()
    }
}

impl ConnectionForm {
    /// The form of a new data source: the engine's local server, no database yet.
    pub fn new(engine: UrlEngine) -> Self {
        Self::from_fields(ConnectionFields {
            engine: engine.engine(),
            host: "localhost".to_owned(),
            port: engine.default_port(),
            database: String::new(),
            user: None,
            path: String::new(),
        })
    }

    /// The form of a proposed data source.
    pub fn from_fields(fields: ConnectionFields) -> Self {
        let url = fields.to_url().unwrap_or_default();
        Self { fields, url }
    }

    pub fn fields(&self) -> &ConnectionFields {
        &self.fields
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    pub fn set_host(&mut self, host: &str) {
        self.edit(|fields| fields.host = host.to_owned());
    }

    pub fn set_port(&mut self, port: u16) {
        self.edit(|fields| fields.port = port);
    }

    pub fn set_database(&mut self, database: &str) {
        self.edit(|fields| fields.database = database.to_owned());
    }

    /// An empty name is no user.
    pub fn set_user(&mut self, user: &str) {
        self.edit(|fields| fields.user = (!user.is_empty()).then(|| user.to_owned()));
    }

    pub fn set_path(&mut self, path: &str) {
        self.edit(|fields| fields.path = path.to_owned());
    }

    /// Keeps `url` as typed. When it parses the fields follow it; otherwise they stay
    /// as they were and the error says why.
    pub fn set_url(&mut self, url: &str) -> Result<(), UrlError> {
        self.url = url.to_owned();
        self.fields = url.parse()?;
        Ok(())
    }

    fn edit(&mut self, change: impl FnOnce(&mut ConnectionFields)) {
        change(&mut self.fields);
        self.url = self.fields.to_url().unwrap_or_default();
    }
}

#[cfg(test)]
mod tests {
    use df_driver_api::Engine;

    use super::*;

    #[test]
    fn a_new_form_shows_the_url_of_its_defaults() {
        let form = ConnectionForm::new(UrlEngine::MySql);
        assert_eq!(form.url(), "mysql://localhost:3306");
    }

    #[test]
    fn each_field_rewrites_the_url() {
        let mut form = ConnectionForm::new(UrlEngine::Postgres);
        form.set_host("::1");
        form.set_port(6000);
        form.set_database("shop");
        form.set_user("audit");
        assert_eq!(form.url(), "postgres://audit@[::1]:6000/shop");
        form.set_user("");
        assert_eq!(form.url(), "postgres://[::1]:6000/shop");
    }

    #[test]
    fn a_url_rewrites_the_fields_and_stays_as_typed() {
        let mut form = ConnectionForm::new(UrlEngine::Postgres);
        assert_eq!(form.set_url("jdbc:mariadb://db/shop"), Ok(()));
        assert_eq!(form.url(), "jdbc:mariadb://db/shop");
        assert_eq!(form.fields().engine, Engine::MariaDb);
        assert_eq!(form.fields().database, "shop");
    }

    #[test]
    fn a_bad_url_leaves_the_fields_until_a_field_rewrites_it() {
        let mut form = ConnectionForm::new(UrlEngine::Postgres);
        let before = form.fields().clone();
        assert_eq!(form.set_url("postgres://db:x"), Err(UrlError::InvalidPort));
        assert_eq!(form.fields(), &before);
        assert_eq!(form.url(), "postgres://db:x");
        form.set_database("shop");
        assert_eq!(form.url(), "postgres://localhost:5432/shop");
    }

    #[test]
    fn a_sqlite_form_has_a_path_and_no_url() {
        let mut fields = ConnectionForm::new(UrlEngine::Postgres).fields().clone();
        fields.engine = Engine::Sqlite;
        let mut form = ConnectionForm::from_fields(fields);
        assert_eq!(form.url(), "");
        form.set_path("/data/shop.sqlite");
        assert_eq!(form.fields().path, "/data/shop.sqlite");
        assert_eq!(form.url(), "");
    }

    #[test]
    fn debug_output_leaves_the_url_out() {
        let mut form = ConnectionForm::new(UrlEngine::Postgres);
        assert_eq!(
            form.set_url("postgres://ann:hunter2@db"),
            Err(UrlError::Password)
        );
        assert!(!format!("{form:?}").contains("hunter2"));
    }
}
