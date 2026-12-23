//! Buffers written as one string in tests: `|` is a caret and `[..]` a selection.

use super::Buffer;

pub fn buffer(marked: &str) -> Buffer {
    let mut text = String::new();
    let mut selections = Vec::new();
    let mut open = 0;
    for c in marked.chars() {
        match c {
            '|' => selections.push(text.len()..text.len()),
            '[' => open = text.len(),
            ']' => selections.push(open..text.len()),
            c => text.push(c),
        }
    }
    let mut buffer = Buffer::new(text);
    if !selections.is_empty() {
        buffer.selections = selections;
    }
    buffer
}

pub fn marked(buffer: &Buffer) -> String {
    let mut text = buffer.text().to_owned();
    for selection in buffer.selections().iter().rev() {
        if selection.is_empty() {
            text.insert(selection.end, '|');
        } else {
            text.insert(selection.end, ']');
            text.insert(selection.start, '[');
        }
    }
    text
}
