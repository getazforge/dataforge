use anyhow::anyhow;
use df_core::TxMode;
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

fn missing(key: &str) -> OpError {
    OpError::Failed(anyhow!("parameter `{key}` is missing"))
}

fn wrong_type(key: &str, expected: &str) -> OpError {
    OpError::Failed(anyhow!("parameter `{key}` should be {expected}"))
}
