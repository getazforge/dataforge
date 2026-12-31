//! What a view shows of a value while its parts arrive.

use super::format::{Markup, Writer};
use super::{Content, Part, hex_view, human_size};

/// The parts read so far, and how they are written: bytes as hex, JSON and XML on
/// indented lines unless their raw text is asked for, and any other text as it is.
#[derive(Debug)]
pub struct Reading {
    content: Content,
    size: u64,
    more: bool,
    markup: Option<Markup>,
    /// `None` for what is written as it is.
    writer: Option<Writer>,
}

impl Reading {
    /// Starts with the first part of a value; [`Self::text`] has what to show.
    pub fn new(first: Part, raw: bool) -> Self {
        let markup = match &first.content {
            Content::Text(text) => Markup::of(text),
            Content::Null | Content::Binary(_) => None,
        };
        Self {
            content: first.content,
            size: first.size,
            more: first.more,
            markup,
            writer: markup.filter(|_| !raw).map(Writer::new),
        }
    }

    /// Whether it can be shown both formatted and raw.
    pub fn can_format(&self) -> bool {
        self.markup.is_some()
    }

    /// Whether it shows as rows of hex, which only read whole.
    pub fn is_hex(&self) -> bool {
        matches!(self.content, Content::Binary(_))
    }

    pub fn has_more(&self) -> bool {
        self.more
    }

    /// Shows its raw text, or formats it; [`Self::text`] has what to show then.
    pub fn set_raw(&mut self, raw: bool) {
        self.writer = self.markup.filter(|_| !raw).map(Writer::new);
    }

    /// All that was read. To be asked for once, before more parts are added.
    pub fn text(&mut self) -> String {
        match &self.content {
            Content::Null => String::new(),
            Content::Binary(bytes) => hex_view(bytes, 0),
            Content::Text(text) => written(&mut self.writer, text),
        }
    }

    /// Takes the next part, and returns what it adds to the text shown.
    pub fn add(&mut self, part: Part) -> String {
        (self.size, self.more) = (part.size, part.more);
        match (&mut self.content, part.content) {
            (Content::Binary(held), Content::Binary(next)) => {
                let shown = hex_view(&next, held.len());
                held.extend(next);
                shown
            }
            (Content::Text(held), Content::Text(next)) => {
                held.push_str(&next);
                written(&mut self.writer, &next)
            }
            // Every part of a value is of the kind of the first one.
            _ => String::new(),
        }
    }

    /// The size of the value, and how much of it is shown when that is not all.
    pub fn label(&self) -> String {
        let of = |shown: String, whole| match self.more {
            true => format!("{shown} of {whole}"),
            false => whole,
        };
        match &self.content {
            Content::Null => String::new(),
            Content::Binary(bytes) => of(human_size(bytes.len() as u64), human_size(self.size)),
            Content::Text(text) => of(text.chars().count().to_string(), characters(self.size)),
        }
    }
}

fn written(writer: &mut Option<Writer>, text: &str) -> String {
    match writer {
        Some(writer) => writer.write(text),
        None => text.to_owned(),
    }
}

pub(super) fn characters(count: u64) -> String {
    match count {
        1 => "1 character".to_owned(),
        _ => format!("{count} characters"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(content: Content, size: u64, more: bool) -> Part {
        Part {
            content,
            size,
            more,
        }
    }

    fn text(text: &str, size: u64, more: bool) -> Part {
        part(Content::Text(text.to_owned()), size, more)
    }

    #[test]
    fn json_is_formatted_across_its_parts_and_shown_raw() {
        let mut reading = Reading::new(text("{\"a\":[1,", 10, true), false);
        assert!(reading.can_format() && reading.has_more());
        assert_eq!(reading.label(), "8 of 10 characters");
        let first = reading.text();
        let whole = first + &reading.add(text("2]}", 11, false));
        assert_eq!(whole, "{\n  \"a\": [\n    1,\n    2\n  ]\n}");
        assert_eq!(reading.label(), "11 characters");

        reading.set_raw(true);
        assert_eq!(reading.text(), "{\"a\":[1,2]}");
        reading.set_raw(false);
        assert_eq!(reading.text(), whole);
    }

    #[test]
    fn bytes_are_shown_as_hex_with_their_position() {
        let bytes = |byte, len| Content::Binary(vec![byte; len]);
        let mut reading = Reading::new(part(bytes(b'A', 16), 17, true), false);
        assert!(!reading.can_format());
        assert_eq!(reading.label(), "16 B of 17 B");
        assert!(reading.text().starts_with("00000000  41 41"));
        let next = reading.add(part(bytes(0, 1), 17, false));
        assert!(next.starts_with("00000010  00"), "{next}");
        assert_eq!(reading.label(), "17 B");
    }

    #[test]
    fn any_other_text_stays_as_it_is() {
        let mut reading = Reading::new(text("[INFO] a", 8, false), false);
        assert!(!reading.can_format());
        assert_eq!(reading.text(), "[INFO] a");
    }
}
