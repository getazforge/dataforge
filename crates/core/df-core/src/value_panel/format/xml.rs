use super::new_line;

const COMMENT: &str = "<!--";
const CDATA: &str = "<![CDATA[";

/// What a `<` begins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Open,
    Close,
    Comment,
    Data,
    Instruction,
    Declaration,
}

impl Kind {
    /// `None` while more characters are needed to tell.
    fn of(start: &str) -> Option<Self> {
        match start {
            "<" => None,
            COMMENT => Some(Self::Comment),
            CDATA => Some(Self::Data),
            _ if COMMENT.starts_with(start) || CDATA.starts_with(start) => None,
            _ if start.starts_with("</") => Some(Self::Close),
            _ if start.starts_with("<?") => Some(Self::Instruction),
            _ if start.starts_with("<!") => Some(Self::Declaration),
            _ => Some(Self::Open),
        }
    }
}

#[derive(Debug)]
enum State {
    Text,
    /// After a `<`, with what was read since.
    Start(String),
    Inside(Kind),
}

/// It follows the tags without checking their names, so that any text comes out.
#[derive(Debug)]
pub struct Xml {
    state: State,
    /// The elements open, each with whether it holds text: then all in it stays in line.
    open: Vec<bool>,
    /// The last thing written opened an element.
    opened: bool,
    /// Something was written.
    started: bool,
    /// Between the parts of an element; only text after it says that it counts.
    space: String,
    /// The last characters inside a tag.
    last: [char; 2],
    quote: Option<char>,
    /// How many `[` of a declaration are open.
    brackets: usize,
}

impl Default for Xml {
    fn default() -> Self {
        Self {
            state: State::Text,
            open: Vec::new(),
            opened: false,
            started: false,
            space: String::new(),
            last: ['\0'; 2],
            quote: None,
            brackets: 0,
        }
    }
}

impl Xml {
    pub fn push(&mut self, c: char, out: &mut String) {
        match &mut self.state {
            State::Text => self.text(c, out),
            State::Start(start) => {
                start.push(c);
                let Some(kind) = Kind::of(start) else {
                    return;
                };
                let start = std::mem::take(start);
                self.begin(kind, out);
                self.state = State::Inside(kind);
                self.last = ['\0'; 2];
                // The last one may already end it.
                out.push_str(&start[..start.len() - c.len_utf8()]);
                self.inside(kind, c, out);
            }
            State::Inside(kind) => {
                let kind = *kind;
                self.inside(kind, c, out);
            }
        }
    }

    fn in_line(&self) -> bool {
        self.open.last().copied().unwrap_or(false)
    }

    fn text(&mut self, c: char, out: &mut String) {
        if c == '<' {
            self.state = State::Start("<".to_owned());
        } else if c.is_whitespace() && !self.in_line() {
            self.space.push(c);
        } else {
            self.holds_text(out);
            out.push(c);
        }
    }

    fn holds_text(&mut self, out: &mut String) {
        out.push_str(&std::mem::take(&mut self.space));
        if let Some(in_line) = self.open.last_mut() {
            *in_line = true;
        }
        (self.opened, self.started) = (false, true);
    }

    /// Goes where what begins is to be written.
    fn begin(&mut self, kind: Kind, out: &mut String) {
        if kind == Kind::Data {
            self.holds_text(out);
            return;
        }
        self.space.clear();
        let in_line = match kind {
            Kind::Close => self.open.pop().unwrap_or(false) || self.opened,
            _ => self.in_line(),
        };
        if self.started && !in_line {
            new_line(self.open.len(), out);
        }
        (self.opened, self.started) = (false, true);
    }

    fn inside(&mut self, kind: Kind, c: char, out: &mut String) {
        out.push(c);
        let before = self.last;
        self.last = [before[1], c];
        let ends = match kind {
            Kind::Comment => before == ['-', '-'],
            Kind::Data => before == [']', ']'],
            Kind::Instruction => before[1] == '?',
            Kind::Close => true,
            Kind::Open => {
                match self.quote {
                    Some(quote) if quote == c => self.quote = None,
                    None if matches!(c, '"' | '\'') => self.quote = Some(c),
                    _ => {}
                }
                self.quote.is_none()
            }
            Kind::Declaration => {
                match c {
                    '[' => self.brackets += 1,
                    ']' => self.brackets = self.brackets.saturating_sub(1),
                    _ => {}
                }
                self.brackets == 0
            }
        };
        if c != '>' || !ends {
            return;
        }
        self.state = State::Text;
        if kind == Kind::Open && before[1] != '/' {
            // An element in a line of text is part of that line.
            self.open.push(self.in_line());
            self.opened = true;
        }
    }
}
