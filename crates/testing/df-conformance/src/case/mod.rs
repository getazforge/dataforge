//! The case format of `tests/conformance/schema/case.schema.json`.

mod load;

use std::collections::BTreeMap;

use serde::Deserialize;

pub use load::load_all;

#[derive(Debug, Deserialize)]
pub struct Case {
    pub id: String,
    pub parity_row: String,
    pub kind: Kind,
    pub engine: String,
    pub title: String,
    #[serde(default)]
    pub setup: Vec<String>,
    pub action: Action,
    pub expect: Expect,
    #[serde(default)]
    pub teardown: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Parity,
    Improvement,
}

#[derive(Debug, Deserialize)]
pub struct Action {
    pub op: String,
    #[serde(default)]
    pub params: serde_yaml::Mapping,
}

#[derive(Debug, Default, Deserialize)]
pub struct Expect {
    #[serde(default)]
    pub emitted_sql: Vec<String>,
    #[serde(default)]
    pub state: Vec<StateCheck>,
    pub error: Option<String>,
    pub golden: Option<String>,
    #[serde(default)]
    pub report: Vec<String>,
    #[serde(default)]
    pub limits: BTreeMap<String, f64>,
}

#[derive(Debug, Deserialize)]
pub struct StateCheck {
    pub query: String,
    pub rows: Vec<Vec<serde_yaml::Value>>,
}

impl StateCheck {
    /// Expected rows as text, the way the server prints values; `None` is NULL.
    pub fn expected_rows(&self) -> Vec<Vec<Option<String>>> {
        self.rows
            .iter()
            .map(|row| row.iter().map(value_text).collect())
            .collect()
    }
}

fn value_text(value: &serde_yaml::Value) -> Option<String> {
    match value {
        serde_yaml::Value::Null => None,
        serde_yaml::Value::Bool(b) => Some(if *b { "t" } else { "f" }.to_owned()),
        serde_yaml::Value::Number(n) => Some(n.to_string()),
        serde_yaml::Value::String(s) => Some(s.clone()),
        other => Some(
            serde_yaml::to_string(other)
                .unwrap_or_default()
                .trim()
                .to_owned(),
        ),
    }
}
