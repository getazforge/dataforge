//! Text from a server as it is safe to read: nothing in it hides or reorders the rest.

use std::borrow::Cow;

/// `text` with its control and bidirectional characters written as escapes. Line breaks
/// and tabs stay: they look like what they are.
pub fn visible(text: &str) -> Cow<'_, str> {
    if !text.contains(is_hidden) {
        return text.into();
    }
    let mut shown = String::with_capacity(text.len());
    for c in text.chars() {
        if is_hidden(c) {
            shown.extend(c.escape_default());
        } else {
            shown.push(c);
        }
    }
    shown.into()
}

fn is_hidden(c: char) -> bool {
    match c {
        '\n' | '\t' => false,
        // The marks, embeddings, overrides and isolates of the bidirectional algorithm.
        '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => {
            true
        }
        _ => c.is_control(),
    }
}

#[cfg(test)]
mod tests {
    use super::visible;

    #[test]
    fn what_hides_or_reorders_text_is_written_out() {
        for (text, shown) in [
            ("plain ñ 😀 עברית", "plain ñ 😀 עברית"),
            ("a\tb\nc", "a\tb\nc"),
            ("user\u{202e}nimda", "user\\u{202e}nimda"),
            ("\u{2066}a\u{2069}\u{200f}", "\\u{2066}a\\u{2069}\\u{200f}"),
            ("a\0b\u{1b}[31m\rc\u{85}", "a\\u{0}b\\u{1b}[31m\\rc\\u{85}"),
        ] {
            assert_eq!(visible(text), shown);
        }
    }
}
