//! The model behind a connection form: its fields, the URL that says the same thing,
//! the clipboard text of a data source and the unsaved data source that a paste or a
//! database file proposes.

mod clipboard;
mod draft;
mod fields;
mod file;
mod form;
mod url;

pub use clipboard::{copy_data_source, draft_from_clipboard};
pub use draft::DataSourceDraft;
pub use fields::{ConnectionFields, UrlEngine};
pub use file::{FileError, draft_from_file};
pub use form::ConnectionForm;
pub use url::UrlError;
