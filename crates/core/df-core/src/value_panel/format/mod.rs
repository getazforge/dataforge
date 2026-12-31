//! JSON and XML laid out on indented lines as their text arrives. Only the space between
//! their parts changes: numbers, names and strings stay as the server wrote them.

mod json;
mod xml;

use serde::de::IgnoredAny;

use json::Json;
use xml::Xml;

const INDENT: &str = "  ";
/// Lines go no further right than this many levels: a small text of tags that never close
/// would otherwise take hundreds of megabytes of spaces.
const DEEPEST: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Markup {
    Json,
    Xml,
}

impl Markup {
    /// What `start`, the first part of a text, is the start of.
    pub fn of(start: &str) -> Option<Self> {
        let text = start.trim_start();
        let mut first = text.chars();
        match (first.next()?, first.next()) {
            ('{' | '[', _) => {
                // A text that is only cut short is JSON too.
                let read = serde_json::from_str::<IgnoredAny>(text);
                read.map_or_else(|error| error.is_eof(), |_| true)
                    .then_some(Self::Json)
            }
            ('<', Some(next)) if next.is_alphabetic() || matches!(next, '?' | '!' | '_') => {
                Some(Self::Xml)
            }
            _ => None,
        }
    }
}

/// Writes a text part by part.
#[derive(Debug)]
pub(super) enum Writer {
    Json(Json),
    Xml(Xml),
}

impl Writer {
    pub fn new(markup: Markup) -> Self {
        match markup {
            Markup::Json => Self::Json(Json::default()),
            Markup::Xml => Self::Xml(Xml::default()),
        }
    }

    /// `part`, which follows those written before, laid out.
    pub fn write(&mut self, part: &str) -> String {
        let mut out = String::with_capacity(part.len() * 2);
        for c in part.chars() {
            match self {
                Self::Json(json) => json.push(c, &mut out),
                Self::Xml(xml) => xml.push(c, &mut out),
            }
        }
        out
    }
}

fn new_line(depth: usize, out: &mut String) {
    out.push('\n');
    out.extend(std::iter::repeat_n(INDENT, depth.min(DEEPEST)));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn formatted(text: &str) -> String {
        let markup = Markup::of(text).unwrap();
        let whole = Writer::new(markup).write(text);
        // Wherever the parts are cut.
        let mut writer = Writer::new(markup);
        let by_character: String = text
            .chars()
            .map(|c| writer.write(c.encode_utf8(&mut [0; 4])))
            .collect();
        assert_eq!(by_character, whole);
        whole
    }

    #[test]
    fn json_is_told_by_its_start() {
        for (text, is) in [
            ("{\"a\": [1, {\"b\": \"cut he", true),
            (" [1, 2]", true),
            ("[tr", true),
            ("{}", true),
            ("[INFO] started", false),
            ("{1,2}", false),
            ("{\"a\": 1} {\"a\": 2}", false),
            ("42", false),
            ("", false),
        ] {
            assert_eq!(Markup::of(text) == Some(Markup::Json), is, "{text}");
        }
    }

    #[test]
    fn xml_is_told_by_its_first_tag() {
        for (text, is) in [
            ("<?xml version=\"1.0\"?><a/>", true),
            ("\n<note>", true),
            ("<!-- a -->", true),
            ("<3", false),
            ("< b", false),
            ("a <b>", false),
        ] {
            assert_eq!(Markup::of(text) == Some(Markup::Xml), is, "{text}");
        }
    }

    #[test]
    fn json_goes_one_value_per_line() {
        assert_eq!(
            formatted(r#"{"a":[1.50,-2e400 ,"x, {\"y\\"],"é" : {}, "b":[ ],"a":null}"#),
            r#"{
  "a": [
    1.50,
    -2e400,
    "x, {\"y\\"
  ],
  "é": {},
  "b": [],
  "a": null
}"#
        );
    }

    #[test]
    fn xml_goes_one_element_per_line_and_text_stays_whole() {
        assert_eq!(
            formatted(
                "<?xml version=\"1.0\"?><!DOCTYPE a [<!ENTITY b \"c\">]>\
                 <a>\n <b x=\"1>0\"/>  <c>two  words</c><d></d>\
                 <p>some <b>bold</b> <i>text</i> <br/> here</p>\
                 <!-- <no> --><e><![CDATA[<f>]] >]]></e></a>\n"
            ),
            "<?xml version=\"1.0\"?>\n\
             <!DOCTYPE a [<!ENTITY b \"c\">]>\n\
             <a>\n  \
               <b x=\"1>0\"/>\n  \
               <c>two  words</c>\n  \
               <d></d>\n  \
               <p>some <b>bold</b> <i>text</i> <br/> here</p>\n  \
               <!-- <no> -->\n  \
               <e><![CDATA[<f>]] >]]></e>\n\
             </a>"
        );
    }

    #[test]
    fn markup_that_does_not_close_is_still_written() {
        assert_eq!(formatted("<a></b></c><d"), "<a></b>\n</c>\n<d");
        assert_eq!(formatted("<a><![CD"), "<a>");
    }

    #[test]
    fn deep_markup_stops_moving_right() {
        let written = formatted(&"<a>".repeat(1_000));
        let last = written.lines().last().unwrap();
        assert_eq!(last, format!("{}<a>", INDENT.repeat(DEEPEST)));
    }
}
