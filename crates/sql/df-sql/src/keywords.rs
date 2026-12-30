//! The keywords of PostgreSQL, reserved or not, as `pg_get_keywords()` lists them in
//! version 17, and in [`plain`] the ones of each dialect that only ever read as keywords.
//! The formatter uses them to tell keywords from identifiers.
//!
//! `quote.rs` keeps its own list of the keywords that need quoting; it can later be
//! derived from this one by adding each word's category.

mod list;
mod plain;

pub use plain::{is_plain_keyword, plain_keywords};

use list::KEYWORDS;

/// Whether `word` is a keyword of PostgreSQL, in any case.
pub fn is_keyword(word: &str) -> bool {
    KEYWORDS
        .binary_search(&word.to_ascii_lowercase().as_str())
        .is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_is_sorted() {
        assert!(KEYWORDS.is_sorted());
    }

    #[test]
    fn matches_any_case_and_not_identifiers() {
        assert!(is_keyword("SeLeCt"));
        assert!(is_keyword("where"));
        assert!(!is_keyword("categories"));
    }
}
