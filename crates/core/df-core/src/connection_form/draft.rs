use df_driver_api::SslMode;
use forge_ssh::SshConfig;

use super::{ConnectionFields, UrlError};

/// The data source a paste or a URL proposes, for the user to confirm. It is not saved and holds
/// no password.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataSourceDraft {
    /// From a URL, `database@host`, or the host alone when it names no database. From
    /// a file, its name without the extension.
    pub name: String,
    pub fields: ConnectionFields,
    pub read_only: bool,
    /// Only a copied data source carries it: a URL and a file get the default.
    pub ssl_mode: SslMode,
    /// The bastion, likewise only from a copied data source.
    pub ssh: Option<SshConfig>,
    /// The driver properties, likewise.
    pub properties: Vec<(String, String)>,
}

impl DataSourceDraft {
    pub fn from_url(url: &str) -> Result<Self, UrlError> {
        let fields: ConnectionFields = url.parse()?;
        let name = match fields.database.as_str() {
            "" => fields.host.clone(),
            database => format!("{database}@{}", fields.host),
        };
        Ok(Self {
            name,
            fields,
            read_only: false,
            ssl_mode: SslMode::default(),
            ssh: None,
            properties: Vec::new(),
        })
    }
}

/// `name`, or else the first of `name [2]`, `name [3]`, … that is not taken.
pub(crate) fn free_name(name: String, taken: &[&str]) -> String {
    if !taken.contains(&name.as_str()) {
        return name;
    }
    let mut n = 2_usize;
    loop {
        let candidate = format!("{name} [{n}]");
        if !taken.contains(&candidate.as_str()) {
            return candidate;
        }
        n += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_the_draft_after_database_and_host() {
        for (url, name) in [
            ("jdbc:postgresql://127.0.0.1:55432/shop", "shop@127.0.0.1"),
            ("mysql://[::1]/shop", "shop@::1"),
            ("postgres://db.example.test", "db.example.test"),
        ] {
            assert_eq!(
                DataSourceDraft::from_url(url).map(|draft| draft.name),
                Ok(name.to_owned())
            );
        }
    }
}
