//! The model behind a connection form: its fields, the URL that says the same thing,
//! the clipboard text of a data source and the unsaved data source a paste proposes.

mod clipboard;
mod draft;
mod fields;
mod form;
mod url;

pub use clipboard::{copy_data_source, draft_from_clipboard};
pub use draft::DataSourceDraft;
pub use fields::{ConnectionFields, UrlEngine};
pub use form::ConnectionForm;
pub use url::UrlError;
