//! What can be named where the caret is, for the completion of an expression that is still
//! being typed.

use super::lexer::{Kind, Lexer};
use super::split;

#[derive(Debug, PartialEq, Eq)]
pub struct Site {
    pub place: Place,
    /// Named with `getSiblingDB`; `None` for the session's own.
    pub database: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Place {
    /// After `db.`: a collection or a method of the database.
    Database,
    /// In the string of `getCollection("`.
    CollectionName,
    /// After `db.a.`: a method of the collection, or the rest of its name.
    Collection(String),
    /// After a call on a collection, such as `find().`: what can follow the named method.
    Chain(String),
    /// A field of the collection, as a name or in a string.
    Field { collection: String, quoted: bool },
}

/// What can be typed at byte `caret` of `text`, in place of the word that starts at byte
/// `word`.
pub fn site(text: &str, word: usize) -> Option<Site> {
    let head = text.get(..word)?;
    // `"$name` in an aggregate stands for a field.
    let (head, path) = match head.strip_suffix('$') {
        Some(head) => (head, true),
        None => (head, false),
    };
    let (head, quoted) = match head.strip_suffix(['"', '\'']) {
        Some(head) => (head, true),
        None => (head, false),
    };
    if path && !quoted {
        return None;
    }
    let statement = split(head).pop()?;
    // A line that ended the statement before the caret leaves nothing to go on with.
    let ended = head[statement.span.end..].contains('\n');
    let mut lexer = Lexer::new(statement.text);
    let mut tokens = Vec::new();
    while let Some(token) = lexer.next().ok()? {
        tokens.push(token.kind);
    }
    if ended && open_brackets(&tokens).is_empty() && tokens.last() != Some(&Kind::Symbol('.')) {
        return None;
    }
    read(&tokens, quoted, path)
}

fn read(tokens: &[Kind], quoted: bool, path: bool) -> Option<Site> {
    let [Kind::Word(db), rest @ ..] = tokens else {
        return None;
    };
    if db != "db" {
        return None;
    }
    let mut database = None;
    let mut collection: Option<String> = None;
    let mut method: Option<&str> = None;
    let mut rest = rest;
    let place = loop {
        match rest {
            [Kind::Symbol('.')] if !quoted => {
                break match (method, collection) {
                    (Some(method), _) => Place::Chain(method.to_owned()),
                    (None, Some(collection)) => Place::Collection(collection),
                    (None, None) => Place::Database,
                };
            }
            [
                Kind::Symbol('.'),
                Kind::Word(name),
                Kind::Symbol('('),
                args @ ..,
            ] => {
                let close = closing(args);
                match (name.as_str(), args) {
                    ("getSiblingDB", [Kind::Text(name), Kind::Symbol(')'), ..]) => {
                        database = Some(name.clone());
                    }
                    ("getCollection", [Kind::Text(name), Kind::Symbol(')'), ..]) => {
                        collection = Some(name.clone());
                    }
                    ("getCollection", []) if quoted && !path => break Place::CollectionName,
                    _ => {
                        method = method.or(Some(name));
                        if close.is_none() {
                            let field = names_a_field(name, args, quoted, path);
                            let collection = collection.filter(|_| field)?;
                            break Place::Field { collection, quoted };
                        }
                    }
                }
                rest = &args[close? + 1..];
            }
            [Kind::Symbol('.'), Kind::Word(name), after @ ..] if method.is_none() => {
                add_name(&mut collection, name);
                rest = after;
            }
            [
                Kind::Symbol('['),
                Kind::Text(name),
                Kind::Symbol(']'),
                after @ ..,
            ] if method.is_none() => {
                add_name(&mut collection, name);
                rest = after;
            }
            _ => return None,
        }
    };
    Some(Site { place, database })
}

/// Whether the caret, among the arguments read so far of `method`, is where a field's name
/// goes.
fn names_a_field(method: &str, args: &[Kind], quoted: bool, path: bool) -> bool {
    let open = open_brackets(args);
    let last = args.last();
    let in_object = open.last() == Some(&'{') && matches!(last, Some(Kind::Symbol('{' | ',')));
    let first_of_distinct = method == "distinct" && args.is_empty() && quoted;
    in_object || path || first_of_distinct
}

fn open_brackets(tokens: &[Kind]) -> Vec<char> {
    let mut open = Vec::new();
    for token in tokens {
        match token {
            Kind::Symbol(bracket @ ('(' | '[' | '{')) => open.push(*bracket),
            Kind::Symbol(')' | ']' | '}') => {
                open.pop();
            }
            _ => {}
        }
    }
    open
}

/// Where the parenthesis that was opened before `tokens` closes.
fn closing(tokens: &[Kind]) -> Option<usize> {
    let mut depth = 0_usize;
    for (at, token) in tokens.iter().enumerate() {
        match token {
            Kind::Symbol('(' | '[' | '{') => depth += 1,
            Kind::Symbol(')') if depth == 0 => return Some(at),
            Kind::Symbol(')' | ']' | '}') => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    None
}

/// Adds to the collection's name, which can have points in it.
fn add_name(collection: &mut Option<String>, name: &str) {
    *collection = Some(match collection.take() {
        Some(start) => format!("{start}.{name}"),
        None => name.to_owned(),
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The place at the `|` of `marked`, where the typed word starts.
    fn place(marked: &str) -> Option<Place> {
        let word = marked.find('|').expect("every case marks its caret");
        site(&marked.replacen('|', "", 1), word).map(|site| site.place)
    }

    #[test]
    fn says_what_can_be_named_at_the_caret() {
        let field = |quoted| {
            Some(Place::Field {
                collection: "c".to_owned(),
                quoted,
            })
        };
        let collection = |name: &str| Some(Place::Collection(name.to_owned()));
        let chain = |name: &str| Some(Place::Chain(name.to_owned()));
        let cases = [
            ("db.|", Some(Place::Database)),
            ("db.c.|", collection("c")),
            ("db.a.b.|", collection("a.b")),
            ("db['a b'].|", collection("a b")),
            ("db.getCollection('c').|", collection("c")),
            ("db.getCollection(\"|", Some(Place::CollectionName)),
            ("db.c.find().|", chain("find")),
            ("db.c.find({a: 1}).sort({a: 1}).|", chain("find")),
            ("db.c\n  .find()\n  .|", chain("find")),
            ("db.c.find({|", field(false)),
            ("db.c.find({a: 1,\n |", field(false)),
            ("db.c.find({a: {|", field(false)),
            ("db.c.find({\"|", field(true)),
            ("db.c.find().sort({|", field(false)),
            ("db.c.aggregate([{$group: {_id: \"$|", field(true)),
            ("db.c.distinct(\"|", field(true)),
            // A value, not a name.
            ("db.c.find({a: |", None),
            ("db.c.find({a: \"|", None),
            ("db.c.find(|", None),
            ("db.c.find({a: [1, |", None),
            ("db.c.find({$|", None),
            // No expression to go on with.
            ("|", None),
            ("db|", None),
            ("select x.|", None),
            ("db.c.find()\n|", None),
            ("db.c.find()\ndb.|", Some(Place::Database)),
            ("// db.\n|", None),
        ];
        for (marked, expected) in cases {
            assert_eq!(place(marked), expected, "{marked}");
        }
    }

    #[test]
    fn the_database_is_that_of_get_sibling_db() {
        let text = "db.getSiblingDB('shop').";
        let found = site(text, text.len()).expect("a site");
        assert_eq!(found.database.as_deref(), Some("shop"));
    }
}
