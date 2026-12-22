use super::{ConnectionFields, UrlError};

/// The data source a URL proposes, for the user to confirm. It is not saved and holds
/// no password.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataSourceDraft {
    /// `database@host`, or the host alone when the URL names no database.
    pub name: String,
    pub fields: ConnectionFields,
}

impl DataSourceDraft {
    pub fn from_url(url: &str) -> Result<Self, UrlError> {
        let fields: ConnectionFields = url.parse()?;
        let name = match fields.database.as_str() {
            "" => fields.host.clone(),
            database => format!("{database}@{}", fields.host),
        };
        Ok(Self { name, fields })
    }
}

/// What pasting `text` into the explorer offers: a draft when it is a connection URL,
/// nothing otherwise.
pub fn draft_from_clipboard(text: &str) -> Option<DataSourceDraft> {
    DataSourceDraft::from_url(text).ok()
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

    #[test]
    fn a_paste_offers_a_draft_only_for_a_url() {
        assert!(draft_from_clipboard("jdbc:mysql://127.0.0.1:53306/shop").is_some());
        for text in ["", "shop", "select * from shop", "https://example.test"] {
            assert_eq!(draft_from_clipboard(text), None, "{text}");
        }
    }
}
