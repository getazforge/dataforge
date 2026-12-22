//! The model behind a connection form: its fields, the URL that says the same thing,
//! and the unsaved data source a URL proposes.

mod draft;
mod fields;
mod form;
mod url;

pub use draft::{DataSourceDraft, draft_from_clipboard};
pub use fields::{ConnectionFields, UrlEngine};
pub use form::ConnectionForm;
pub use url::UrlError;
