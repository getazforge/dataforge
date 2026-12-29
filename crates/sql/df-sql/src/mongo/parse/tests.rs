use super::*;

fn read(text: &str) -> Result<Value, SyntaxError> {
    let mut parser = Parser::new(text)?;
    let value = parser.value()?;
    parser.expect_end()?;
    Ok(value)
}

#[test]
fn what_the_shell_writes_is_read_back_as_the_same_value() {
    for text in [
        "null",
        "true",
        "-5",
        "Long(\"5\")",
        "Double(5.0)",
        "5.25",
        "Decimal128(\"1.10\")",
        "\"a\\\"\\\\\\n\\u0001ñ\"",
        "ObjectId(\"0123456789abcdef01234567\")",
        "ISODate(\"2024-05-06T07:08:09.123Z\")",
        "new Date(-62135596800001)",
        "UUID(\"00112233-4455-6677-8899-aabbccddeeff\")",
        "BinData(0, \"AQI=\")",
        "/^a\\d/i",
        "RegExp(\"a/b\", \"\")",
        "Timestamp({t: 5, i: 1})",
        "MinKey()",
        "MaxKey()",
        "[1, [], {}]",
        "{a: 1, \"b c\": {d: \"x\"}, [\"__proto__\"]: 1}",
    ] {
        let value = read(text).unwrap_or_else(|err| panic!("{text}: {err}"));
        assert_eq!(value.shell(), text);
        assert_eq!(
            extended(read(&value.json()).unwrap()),
            Some(value),
            "{text}"
        );
    }
}

#[test]
fn json_keeps_the_types_it_has_no_words_for() {
    let json = |text: &str| read(text).unwrap().json();
    assert_eq!(
        json(
            "{a: [1, 2.0, Long(3), Long(\"5000000000\")], 'b': ObjectId('0123456789abcdef01234567')}"
        ),
        r#"{"a":[1,2.0,{"$numberLong":"3"},5000000000],"b":{"$oid":"0123456789abcdef01234567"}}"#
    );
    assert_eq!(
        read("{a: [1, {}], b: []}").unwrap().pretty_json(),
        "{\n  \"a\": [\n    1,\n    {}\n  ],\n  \"b\": []\n}"
    );
}

#[test]
fn numbers_take_the_type_that_holds_them() {
    assert_eq!(read("2147483647"), Ok(Value::Int(i32::MAX)));
    assert_eq!(read("2147483648"), Ok(Value::Long(2_147_483_648)));
    assert_eq!(read("-.5e-1"), Ok(Value::Double(-0.05)));
    assert_eq!(read("99999999999999999999"), Ok(Value::Double(1e20)));
    assert_eq!(read("-Infinity"), Ok(Value::Double(f64::NEG_INFINITY)));
    for text in ["1x", "1.2.3", "0x10", "1e999", "- a"] {
        assert!(read(text).is_err(), "{text}");
    }
}

#[test]
fn reads_what_people_write_by_hand() {
    assert_eq!(
        read("{ // the name\n a: 'it\\'s', b: [1, 2,], a: 3, }"),
        read("{a: 3, b: [1, 2]}")
    );
    assert_eq!(read(r#""\ud83d\ude00""#), Ok(Value::String("😀".into())));
}

#[test]
fn an_error_says_where() {
    let at = |text: &str| read(text).map_err(|err| err.at).unwrap_err();
    assert_eq!(at("{a 1}"), 3);
    assert_eq!(at("[1, foo()]"), 4);
    assert_eq!(at("[1, foo]"), 4);
    assert_eq!(at("{a: 1"), 5);
    assert_eq!(at("1 2"), 2);
    assert_eq!(at("[\"ab]"), 1);
    assert_eq!(at("ObjectId(\"12\")"), 0);
    assert!(read(&"[".repeat(100_000)).is_err());
}

#[test]
fn extended_json_of_an_unknown_type_is_refused() {
    for text in [
        r#"{"$code":"f"}"#,
        r#"[{"$foo":1,"a":2}]"#,
        r#"{"$oid":"1"}"#,
    ] {
        assert_eq!(extended(read(text).unwrap()), None, "{text}");
    }
    let reference = read(r#"{"$ref":"c","$id":1}"#).unwrap();
    assert_eq!(extended(reference.clone()), Some(reference));
}
