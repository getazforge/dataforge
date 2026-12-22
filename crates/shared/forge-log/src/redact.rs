//! The redaction rule, applied to every field of events and spans.

use tracing_subscriber::field::MakeExt;
use tracing_subscriber::fmt::FormatFields;
use tracing_subscriber::fmt::format;

/// Field name prefixes whose values are never written.
const SENSITIVE: [&str; 2] = ["secret.", "bound."];

pub(crate) fn fields() -> impl for<'w> FormatFields<'w> + Send + Sync + 'static {
    format::debug_fn(|writer, field, value| {
        let name = field.name();
        if name == "message" {
            write!(writer, "{value:?}")
        } else if SENSITIVE.iter().any(|prefix| name.starts_with(prefix)) {
            write!(writer, "{name}=<redacted>")
        } else {
            write!(writer, "{name}={value:?}")
        }
    })
    .delimited(" ")
}
