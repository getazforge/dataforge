//! Values PostgreSQL would round or cut without saying so.

use df_core::Format;
use df_core::import::{ImportOptions, OnError};
use df_driver_api::{Engine, Row};

use super::{Place, options, places};

const COLUMNS: [(&str, &str); 7] = [
    ("price", "numeric(5,2)"),
    ("born", "date"),
    ("at", "timestamp(3)"),
    ("tz", "timestamptz"),
    ("hour", "time(0)"),
    ("code", "char(3)"),
    ("note", "varchar(3)"),
];

/// Each column with a value that is refused, and what is told of it.
const REFUSED: [(&str, &str, &str); 8] = [
    (
        "price",
        "1.005",
        "column price, invalid numeric(5,2) `1.005`",
    ),
    (
        "born",
        "2025-01-02 10:00",
        "column born, invalid date `2025-01-02 10:00`",
    ),
    (
        "at",
        "2025-01-02 03:04:05.1234",
        "column at, invalid timestamp(3) without time zone `2025-01-02 03:04:05.1234`",
    ),
    (
        "tz",
        "2025-01-02 03:04:05.1234567Z",
        "column tz, invalid timestamp with time zone `2025-01-02 03:04:05.1234567Z`",
    ),
    (
        "hour",
        "03:04:05.7",
        "column hour, invalid time(0) without time zone `03:04:05.7`",
    ),
    (
        "note",
        "ab  ",
        "column note, invalid character varying(3) `ab  `",
    ),
    // By the server itself, which names no column.
    ("code", "abcd", "value too long for type character(3)"),
    ("price", "1234.5", "numeric field overflow"),
];

async fn postgres(test: &str) -> Option<Place> {
    let mut place = places(test)
        .await
        .into_iter()
        .find(|p| p.engine == Engine::Postgres)?;
    let columns = COLUMNS.map(|(name, type_name)| format!(", {name} {type_name}"));
    let table = format!("{}.exact", place.schema);
    let create = format!("create table {table} (id integer{})", columns.concat());
    place.run(&create).await;
    Some(place)
}

#[tokio::test]
async fn a_value_postgres_would_change_is_refused() {
    let Some(mut place) = postgres("pg_changed").await else {
        return;
    };
    let table = format!("{}.exact", place.schema);
    for (column, value, reason) in REFUSED {
        let path = place.write(&format!("id,{column}\n1,\n2,{value}\n3,\n"));
        let told = format!("line 3, {reason}");

        let stopped = place.import(&path, "exact", options(Format::Csv)).await;
        let stopped = stopped.expect_err(value).to_string();
        assert_eq!(stopped, format!("no row was imported: {told}"));
        let stored = place.rows(&format!("select id from {table}")).await;
        assert_eq!(stored, Vec::<Row>::new(), "{value}");

        let skip = ImportOptions {
            on_error: OnError::SkipAndReport,
            ..options(Format::Csv)
        };
        let report = place.import(&path, "exact", skip).await.unwrap();
        let rejected: Vec<_> = report.rejected.iter().map(ToString::to_string).collect();
        assert_eq!((report.imported, rejected), (2, vec![told]));
        place.run(&format!("delete from {table}")).await;
    }
}

#[tokio::test]
async fn a_value_postgres_keeps_is_imported() {
    let Some(mut place) = postgres("pg_kept").await else {
        return;
    };
    let path = place.write(
        "id,price,born,at,tz,hour,code,note\n\
         1,1.500,2025-01-02 00:00:00,2025-01-02 03:04:05.120000,\
         2025-01-02 03:04:05.123456Z,03:04:05.0,ab    ,abc\n",
    );
    let report = place.import(&path, "exact", options(Format::Csv)).await;
    assert_eq!(report.unwrap().imported, 1);
    let schema = &place.schema;
    let select = format!(
        "select price::text, born::text, at::text, (tz at time zone 'UTC')::text, hour::text, \
         code::text, note from {schema}.exact"
    );
    let expected = [
        "1.50",
        "2025-01-02",
        "2025-01-02 03:04:05.12",
        "2025-01-02 03:04:05.123456",
        "03:04:05",
        "ab",
        "abc",
    ];
    let expected = expected.map(|text| Some(text.to_owned()));
    assert_eq!(place.rows(&select).await, [expected]);
}
