//! How `information_schema` garbles the expressions it holds.

/// The SQL of an expression as `information_schema` prints it: MySQL 8 escapes its
/// quotes and backslashes once more, and reads its UTF-8 bytes as if each were a
/// character.
pub(super) fn as_written(printed: &str) -> String {
    let bytes: Option<Vec<u8>> = printed.chars().map(|c| u8::try_from(c).ok()).collect();
    // A text that was not garbled is not the UTF-8 of one byte per character.
    let repaired = bytes.and_then(|bytes| String::from_utf8(bytes).ok());
    let mut chars = repaired.as_deref().unwrap_or(printed).chars();
    let mut written = String::with_capacity(printed.len());
    while let Some(c) = chars.next() {
        match c {
            '\\' => written.extend(chars.next()),
            c => written.push(c),
        }
    }
    written
}

#[cfg(test)]
mod tests {
    use super::as_written;

    #[test]
    fn undoes_the_escapes_and_the_double_encoding() {
        for (printed, written) in [
            (
                r"concat(`a`,_utf8mb4\'x\\\'y\')",
                r"concat(`a`,_utf8mb4'x\'y')",
            ),
            (r"_utf8mb4\'\\\\ \\n\'", r"_utf8mb4'\\ \n'"),
            ("`a\u{c3}\u{b1}` <> 1", "`añ` <> 1"),
            ("`añ` + `€`", "`añ` + `€`"),
        ] {
            assert_eq!(as_written(printed), written, "{printed}");
        }
    }
}
