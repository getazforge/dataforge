use super::SyntaxError;
use super::lexer::Kind;
use super::parse::Parser;
use super::value::Value;

/// An expression on a database, as calls to run in order: `db.a.find({}).limit(5)` is
/// `find` and `limit` on the collection `a`. Whether a method exists is the driver's to say.
#[derive(Clone, Debug, PartialEq)]
pub struct Operation {
    /// Named with `getSiblingDB`; `None` for the session's own.
    pub database: Option<String>,
    /// `None` when the calls are the database's.
    pub collection: Option<String>,
    /// Never empty.
    pub calls: Vec<Call>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Call {
    pub name: String,
    pub args: Vec<Value>,
    /// The byte of the text where its name starts.
    pub at: usize,
}

impl Operation {
    pub fn parse(text: &str) -> Result<Self, SyntaxError> {
        let mut parser = Parser::new(text)?;
        match parser.take()? {
            Some(Kind::Word(word)) if word == "db" => {}
            _ => return Err(SyntaxError::new("an expression starts with `db`", 0)),
        }
        let mut operation = Self {
            database: None,
            collection: None,
            calls: Vec::new(),
        };
        while !(parser.is(';') || parser.expect_end().is_ok()) {
            operation.step(&mut parser)?;
        }
        while parser.skip(';')? {}
        parser.expect_end()?;
        match operation.calls.is_empty() {
            true => parser.error("expected a method, such as `.find()`"),
            false => Ok(operation),
        }
    }

    /// Reads one `.name`, `["name"]` or `.name(...)`.
    fn step(&mut self, parser: &mut Parser<'_>) -> Result<(), SyntaxError> {
        let at = parser.at();
        if parser.skip('[')? {
            let Some(Kind::Text(name)) = parser.take()? else {
                return Err(SyntaxError::new("expected a collection name", at));
            };
            parser.expect(']')?;
            return self.name(name, at);
        }
        parser.expect('.')?;
        let at = parser.at();
        let Some(Kind::Word(name)) = parser.take()? else {
            return Err(SyntaxError::new("expected a name", at));
        };
        if !parser.skip('(')? {
            return self.name(name, at);
        }
        let mut args = parser.list(')')?;
        let on_database = self.collection.is_none() && self.calls.is_empty();
        match (name.as_str(), args.as_mut_slice()) {
            ("getSiblingDB", [Value::String(database)]) if on_database => {
                self.database = Some(std::mem::take(database));
            }
            ("getCollection", [Value::String(collection)]) if on_database => {
                self.collection = Some(std::mem::take(collection));
            }
            _ => self.calls.push(Call { name, args, at }),
        }
        Ok(())
    }

    /// Adds to the collection's name, which can have points in it.
    fn name(&mut self, name: String, at: usize) -> Result<(), SyntaxError> {
        if !self.calls.is_empty() {
            return Err(SyntaxError::new(
                format!("`{name}` is not a method call"),
                at,
            ));
        }
        self.collection = Some(match self.collection.take() {
            Some(start) => format!("{start}.{name}"),
            None => name,
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> (Option<String>, Option<String>, Vec<String>) {
        let operation = Operation::parse(text).unwrap_or_else(|err| panic!("{text}: {err}"));
        let calls = operation.calls.iter().map(|call| {
            let args: Vec<_> = call.args.iter().map(Value::shell).collect();
            format!("{}({})", call.name, args.join(", "))
        });
        (operation.database, operation.collection, calls.collect())
    }

    #[test]
    fn reads_the_collection_and_its_calls() {
        let some = |text: &str| Some(text.to_owned());
        assert_eq!(
            read("db.users.find({a: 1}, {b: 0}).sort({a: -1}) . limit(5);"),
            (
                None,
                some("users"),
                vec![
                    "find({a: 1}, {b: 0})".into(),
                    "sort({a: -1})".into(),
                    "limit(5)".into()
                ]
            )
        );
        for text in ["db.a.b.count()", "db['a.b'].count()", "db.a[\"b\"].count()"] {
            assert_eq!(read(text).1, some("a.b"), "{text}");
        }
        let named = super::super::collection("my db", "a\"b");
        assert_eq!(
            read(&format!("{named}.drop()")),
            (some("my db"), some("a\"b"), vec!["drop()".into()])
        );
        assert_eq!(
            read("db.getCollectionNames()"),
            (None, None, vec!["getCollectionNames()".into()])
        );
    }

    #[test]
    fn anything_else_is_an_error_with_its_place() {
        let at = |text: &str| Operation::parse(text).map_err(|err| err.at).unwrap_err();
        assert_eq!(at("select 1"), 0);
        assert_eq!(at(""), 0);
        assert_eq!(at("db"), 2);
        assert_eq!(at("db.users"), 8);
        assert_eq!(at("db.a.find().length"), 12);
        assert_eq!(at("db.a.find() db.b.find()"), 12);
        assert_eq!(at("db.a.find(); db.b.find()"), 13);
        assert_eq!(at("db.a.find(x)"), 10);
        assert_eq!(at("db.a.find("), 10);
    }
}
