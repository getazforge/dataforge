use df_driver_api::{Engine, Row};

use super::*;

const TABLE: &str = "db.getSiblingDB(\"shop\").getCollection(\"c\")";

fn columns(types: &[(&str, &str)]) -> Vec<ColumnInfo> {
    let column = |&(name, type_name): &(&str, &str)| ColumnInfo {
        name: name.to_owned(),
        type_name: type_name.to_owned(),
        nullable: true,
        enum_labels: Vec::new(),
    };
    types.iter().map(column).collect()
}

fn window(types: &[(&str, &str)], rows: &[&[Option<&str>]]) -> Window {
    let column = |&(name, type_name): &(&str, &str)| Column {
        name: name.to_owned(),
        type_name: type_name.to_owned(),
    };
    let row = |cells: &&[Option<&str>]| -> Row {
        let text = |cell: &Option<&str>| cell.map(str::to_owned);
        cells.iter().map(text).collect()
    };
    Window {
        columns: types.iter().map(column).collect(),
        rows: rows.iter().map(row).collect(),
        ..Window::default()
    }
}

fn update(set: &[(&str, Option<&str>)]) -> Change {
    Change::Update {
        row: RowId(vec![(
            "_id".into(),
            "ObjectId(\"0123456789abcdef01234567\")".into(),
        )]),
        set: values(set),
        seen: Vec::new(),
    }
}

fn values(set: &[(&str, Option<&str>)]) -> Vec<(String, Option<String>)> {
    set.iter()
        .map(|(name, value)| ((*name).to_owned(), value.map(str::to_owned)))
        .collect()
}

#[test]
fn a_page_filters_sorts_and_skips() {
    let query = TableQuery {
        table: TABLE,
        engine: Engine::MongoDb,
        filter: " ",
        order: "",
        key: &["_id".to_owned()],
        locator: None,
    };
    assert_eq!(
        query.page(0, 501),
        format!("{TABLE}.find({{}}).sort({{_id: 1}}).limit(501)")
    );
    assert_eq!(
        query.last_rows(500),
        Some(format!("{TABLE}.find({{}}).sort({{_id: -1}}).limit(500)"))
    );
    assert_eq!(query.count(), format!("{TABLE}.countDocuments({{}})"));
    let query = TableQuery {
        filter: "{qty: {$gt: 5}}",
        order: "{qty: -1}",
        ..query
    };
    assert_eq!(
        query.page(1000, 11),
        format!("{TABLE}.find({{qty: {{$gt: 5}}}}).sort({{qty: -1}}).skip(1000).limit(11)")
    );
    assert_eq!(query.last_rows(500), None);
}

#[test]
fn a_change_writes_each_value_in_its_columns_type() {
    let columns = columns(&[
        ("name", "string"),
        ("qty", "int"),
        ("price", "double"),
        ("tags", "array"),
        ("any", MIXED),
    ]);
    let set = [
        ("name", Some("5")),
        ("qty", Some("9")),
        ("price", Some("3")),
        ("tags", Some("[\n  \"a\"\n]")),
        ("any", None),
    ];
    assert_eq!(
        statement(TABLE, &columns, &update(&set)),
        format!(
            "{TABLE}.updateOne({{_id: ObjectId(\"0123456789abcdef01234567\")}}, \
             {{$set: {{name: \"5\", qty: 9, price: Double(3.0), tags: [\"a\"], any: null}}}})"
        )
    );
    let insert = Change::Insert {
        values: values(&[("name", Some("x")), ("qty", None)]),
    };
    assert_eq!(
        statement(TABLE, &columns, &insert),
        format!("{TABLE}.insertOne({{name: \"x\"}})")
    );
}

#[test]
fn a_page_keeps_the_header_and_adds_its_new_fields() {
    let mut columns = columns(&[("_id", "int"), ("a", "string"), ("b", UNKNOWN)]);
    let mut page = window(
        &[("_id", "int"), ("c", "bool"), ("b", "int")],
        &[&[Some("1"), Some("true"), Some("5")]],
    );
    lay_out(&mut columns, &mut page, &mut []);
    let expected = window(
        &[("_id", "int"), ("a", "string"), ("b", "int"), ("c", "bool")],
        &[&[Some("1"), None, Some("5"), Some("true")]],
    );
    assert_eq!(page, expected);
    let mut empty = window(&[], &[]);
    lay_out(&mut columns, &mut empty, &mut []);
    assert_eq!(empty.columns, expected.columns);
}

#[test]
fn a_pending_value_keeps_its_type_when_its_column_turns_out_mixed() {
    let mut columns = columns(&[("a", "string")]);
    let mut pending = [update(&[("a", Some("5"))])];
    let before = statement(TABLE, &columns, &pending[0]);
    let mut page = window(&[("a", "int")], &[&[Some("7")], &[None]]);
    lay_out(&mut columns, &mut page, &mut pending);
    assert_eq!(page, window(&[("a", MIXED)], &[&[Some("7")], &[None]]));
    assert_eq!(pending, [update(&[("a", Some("\"5\""))])]);
    assert_eq!(statement(TABLE, &columns, &pending[0]), before);

    // It stays mixed, so the rows of one page read the same on the next one.
    let mut page = window(&[("a", "string")], &[&[Some("x")]]);
    lay_out(&mut columns, &mut page, &mut pending);
    assert_eq!(page, window(&[("a", MIXED)], &[&[Some("\"x\"")]]));
    assert_eq!(statement(TABLE, &columns, &pending[0]), before);
}

#[test]
fn refuses_what_would_be_stored_as_something_else() {
    let columns = columns(&[("qty", "int"), ("a.b", "int")]);
    let refused = |name: &str, text: &str| check(&columns, name, Some(text)).unwrap_err();
    assert_eq!(
        refused("qty", "many").to_string(),
        "`many` is not a value of type int"
    );
    assert!(matches!(refused("a.b", "1"), CoreError::FieldIsPath(_)));
    assert!(check(&columns, "qty", None).is_ok());
}

#[test]
fn only_arrays_and_objects_open_on_several_lines() {
    assert_eq!(
        nested_json("[1,\"a\"]", "array").as_deref(),
        Some("[\n  1,\n  \"a\"\n]")
    );
    assert_eq!(nested_json("[1]", "string"), None);
    assert_eq!(nested_json("5", MIXED), None);
    assert_eq!(cell_text("[ 1, 'a' ]", "array").unwrap(), "[1,\"a\"]");
    assert!(cell_text("[1", "array").is_err());
}
