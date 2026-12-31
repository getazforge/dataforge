use super::new_line;

#[derive(Debug, Default)]
pub struct Json {
    depth: usize,
    in_string: bool,
    /// The last character was a `\` that escapes the next one.
    escaped: bool,
    /// The last thing written opened an object or an array.
    opened: bool,
}

impl Json {
    pub fn push(&mut self, c: char, out: &mut String) {
        if self.in_string {
            out.push(c);
            self.in_string = self.escaped || c != '"';
            self.escaped = !self.escaped && c == '\\';
            return;
        }
        match c {
            ' ' | '\t' | '\n' | '\r' => {}
            '}' | ']' => {
                self.depth = self.depth.saturating_sub(1);
                if !std::mem::take(&mut self.opened) {
                    new_line(self.depth, out);
                }
                out.push(c);
            }
            ',' => {
                out.push(c);
                new_line(self.depth, out);
            }
            ':' => out.push_str(": "),
            _ => {
                if std::mem::take(&mut self.opened) {
                    new_line(self.depth, out);
                }
                out.push(c);
                if matches!(c, '{' | '[') {
                    self.depth += 1;
                    self.opened = true;
                }
                self.in_string = c == '"';
            }
        }
    }
}
