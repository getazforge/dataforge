use anyhow::anyhow;
use df_core::{OnError, ParamValues, ScriptMode, TxMode};
use serde_yaml::{Mapping, Value};

use super::OpError;

/// Typed access to `action.params`.
#[derive(Debug)]
pub struct Params<'a> {
    map: &'a Mapping,
}

impl<'a> Params<'a> {
    pub fn new(map: &'a Mapping) -> Self {
        Self { map }
    }

    /// A parameter outside `known` means the case needs behaviour the op does not have
    /// yet: the case is pending, not failed.
    pub fn only(&self, known: &[&str]) -> Result<(), OpError> {
        for key in self.map.keys() {
            let key = key.as_str().unwrap_or_default();
            if !known.contains(&key) {
                return Err(OpError::Pending(format!(
                    "parameter `{key}` is not implemented yet"
                )));
            }
        }
        Ok(())
    }

    pub fn str(&self, key: &str) -> Result<&'a str, OpError> {
        self.opt_str(key)?.ok_or_else(|| missing(key))
    }

    pub fn opt_str(&self, key: &str) -> Result<Option<&'a str>, OpError> {
        match self.map.get(key) {
            None => Ok(None),
            Some(value) => value
                .as_str()
                .map(Some)
                .ok_or_else(|| wrong_type(key, "a string")),
        }
    }

    pub fn u64(&self, key: &str) -> Result<u64, OpError> {
        self.map
            .get(key)
            .ok_or_else(|| missing(key))?
            .as_u64()
            .ok_or_else(|| wrong_type(key, "a number"))
    }

    pub fn bool(&self, key: &str, default: bool) -> Result<bool, OpError> {
        match self.map.get(key) {
            None => Ok(default),
            Some(value) => value
                .as_bool()
                .ok_or_else(|| wrong_type(key, "true or false")),
        }
    }

    /// The parameter is absent or explicitly `null`.
    pub fn is_unset(&self, key: &str) -> bool {
        self.map.get(key).is_none_or(Value::is_null)
    }

    /// `tx_mode`: `auto` (the default) or `manual`.
    pub fn tx_mode(&self) -> Result<TxMode, OpError> {
        match self.opt_str("tx_mode")? {
            None | Some("auto") => Ok(TxMode::Auto),
            Some("manual") => Ok(TxMode::Manual),
            Some(other) => Err(OpError::Pending(format!(
                "transaction mode `{other}` is not implemented yet"
            ))),
        }
    }

    /// `on_error` (`stop`, the default, or `continue`) and `transaction`
    /// (`per_statement`, the default, or `single`).
    pub fn script_mode(&self) -> Result<ScriptMode, OpError> {
        let on_error = match self.opt_str("on_error")? {
            None | Some("stop") => OnError::Stop,
            Some("continue") => OnError::Continue,
            Some(other) => return Err(not_implemented("on_error", other)),
        };
        match (self.opt_str("transaction")?, on_error) {
            (None | Some("per_statement"), _) => Ok(ScriptMode::PerStatement(on_error)),
            (Some("single"), OnError::Stop) => Ok(ScriptMode::SingleTransaction),
            (Some(other), _) => Err(not_implemented("transaction", other)),
        }
    }

    /// A mapping of parameter names to values, as text; `null` is NULL. A list or a mapping
    /// is indented JSON, as a user leaves it in an editor of several lines.
    pub fn values(&self, key: &str) -> Result<ParamValues, OpError> {
        let Some(value) = self.map.get(key) else {
            return Ok(ParamValues::new());
        };
        let mapping = value
            .as_mapping()
            .ok_or_else(|| wrong_type(key, "a mapping"))?;
        mapping
            .iter()
            .map(|(name, value)| {
                let name = name
                    .as_str()
                    .ok_or_else(|| wrong_type(key, "named values"))?;
                let text = match value {
                    Value::Null => None,
                    Value::String(text) => Some(text.clone()),
                    Value::Number(number) => Some(number.to_string()),
                    Value::Bool(flag) => Some(flag.to_string()),
                    Value::Sequence(_) | Value::Mapping(_) => {
                        Some(serde_json::to_string_pretty(value)?)
                    }
                    Value::Tagged(_) => return Err(wrong_type(key, "plain values")),
                };
                Ok((name.to_owned(), text))
            })
            .collect()
    }

    /// A nested mapping, such as `update: {key: ..., set: ...}`.
    pub fn mapping(&self, key: &str) -> Result<Params<'a>, OpError> {
        self.map
            .get(key)
            .ok_or_else(|| missing(key))?
            .as_mapping()
            .map(Params::new)
            .ok_or_else(|| wrong_type(key, "a mapping"))
    }

    /// A list of mappings, each read like a set of parameters of its own.
    pub fn list(&self, key: &str) -> Result<Vec<Params<'a>>, OpError> {
        let items = self
            .map
            .get(key)
            .ok_or_else(|| missing(key))?
            .as_sequence()
            .ok_or_else(|| wrong_type(key, "a list"))?;
        items
            .iter()
            .map(|item| {
                item.as_mapping()
                    .map(Params::new)
                    .ok_or_else(|| wrong_type(key, "a list of mappings"))
            })
            .collect()
    }

    /// Like [`Self::list`], but an absent parameter is an empty list.
    pub fn mappings(&self, key: &str) -> Result<Vec<Params<'a>>, OpError> {
        if self.has(key) {
            self.list(key)
        } else {
            Ok(Vec::new())
        }
    }

    /// A list of non-negative numbers; empty when absent.
    pub fn indexes(&self, key: &str) -> Result<Vec<usize>, OpError> {
        let items = match self.map.get(key) {
            None => return Ok(Vec::new()),
            Some(value) => value
                .as_sequence()
                .ok_or_else(|| wrong_type(key, "a list"))?,
        };
        items
            .iter()
            .map(|item| {
                item.as_u64()
                    .and_then(|n| usize::try_from(n).ok())
                    .ok_or_else(|| wrong_type(key, "a list of numbers"))
            })
            .collect()
    }

    /// A list of `true` and `false`.
    pub fn bools(&self, key: &str) -> Result<Vec<bool>, OpError> {
        self.map
            .get(key)
            .ok_or_else(|| missing(key))?
            .as_sequence()
            .ok_or_else(|| wrong_type(key, "a list"))?
            .iter()
            .map(|item| {
                item.as_bool()
                    .ok_or_else(|| wrong_type(key, "a list of true or false"))
            })
            .collect()
    }

    /// Whether the parameter is given at all.
    pub fn has(&self, key: &str) -> bool {
        self.map.contains_key(key)
    }

    /// The single `name: {..}` entry of a mapping that names what it holds.
    pub fn tagged(&self) -> Result<(&'a str, Params<'a>), OpError> {
        match self.entry()? {
            (name, Value::Mapping(map)) => Ok((name, Params::new(map))),
            _ => Err(OpError::Failed(anyhow!(
                "expected one `name: {{..}}` entry, got {:?}",
                self.map
            ))),
        }
    }

    /// The single `name: value` entry of such a mapping, whatever the value is.
    pub fn entry(&self) -> Result<(&'a str, &'a Value), OpError> {
        let mut entries = self.map.iter();
        match (entries.next(), entries.next()) {
            (Some((Value::String(name), value)), None) => Ok((name, value)),
            _ => Err(OpError::Failed(anyhow!(
                "expected one `name: ..` entry, got {:?}",
                self.map
            ))),
        }
    }

    pub fn strings(&self, key: &str) -> Result<Vec<&'a str>, OpError> {
        match self.map.get(key) {
            None => Ok(Vec::new()),
            Some(Value::Sequence(items)) => items
                .iter()
                .map(|v| {
                    v.as_str()
                        .ok_or_else(|| wrong_type(key, "a list of strings"))
                })
                .collect(),
            Some(_) => Err(wrong_type(key, "a list of strings")),
        }
    }
}

fn not_implemented(key: &str, value: &str) -> OpError {
    OpError::Pending(format!("`{key}: {value}` is not implemented yet"))
}

fn missing(key: &str) -> OpError {
    OpError::Failed(anyhow!("parameter `{key}` is missing"))
}

fn wrong_type(key: &str, expected: &str) -> OpError {
    OpError::Failed(anyhow!("parameter `{key}` should be {expected}"))
}
