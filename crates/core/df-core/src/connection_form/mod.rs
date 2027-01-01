//! The model behind a connection form: its fields, the URL that says the same thing,
//! the clipboard text of a data source, the unsaved data source that a paste or a
//! database file proposes and the editing session of the data sources list.

mod clipboard;
mod draft;
mod fields;
mod file;
mod form;
mod sources;
mod ssl_mode;
mod url;

pub use clipboard::{copy_data_source, draft_from_clipboard};
pub use draft::DataSourceDraft;
pub(crate) use draft::free_name;
pub use fields::{ConnectionFields, UrlEngine};
pub use file::{FileError, draft_from_file};
pub use form::ConnectionForm;
pub use sources::{Change, ChangeKind, DataSourceEditor, EditError, SourceId};
pub use ssl_mode::{checks_certificates, ssl_modes};
pub(crate) use ssl_mode::{default_ssl_mode, is_weaker};
pub use url::{PastedUrl, UrlError};
