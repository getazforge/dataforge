//! The DDL of one object, as DataForge writes it for the user.

use df_driver_api::{Engine, Session};
use df_sql::ddl;
use serde::Serialize;

use super::catalog::{CATALOG_TIMEOUT, routine_name};
use super::limits::{ANSWER_BYTES, cut};
use super::read::Bounds;
use super::{AiError, Assistant};
use crate::generate::{index_ddl, sequence_ddl};
use crate::{CoreError, table_ddl, view_ddl};

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Ddl {
    pub ddl: String,
    /// `ddl` is only the start of the object's.
    pub cut: bool,
}

#[derive(Clone, Copy, Debug)]
enum Kind {
    Table,
    View,
    Index,
    Routine,
    Sequence,
}

impl Kind {
    fn named(name: &str) -> Result<Self, AiError> {
        match name {
            "table" => Ok(Self::Table),
            "view" | "materialized_view" => Ok(Self::View),
            "index" => Ok(Self::Index),
            "function" | "procedure" => Ok(Self::Routine),
            "sequence" => Ok(Self::Sequence),
            _ => Err(AiError::Refused(
                "the kind is `table`, `view`, `materialized_view`, `index`, `function`, \
                 `procedure` or `sequence`",
            )),
        }
    }
}

impl Assistant {
    /// The DDL of the `kind` called `object`. A routine with overloads is called as
    /// [`Self::objects`] names it.
    pub async fn ddl(
        &self,
        name: &str,
        kind: &str,
        schema: &str,
        object: &str,
    ) -> Result<Ddl, AiError> {
        let saved = self.shared(name)?;
        let kind = Kind::named(kind)?;
        let mut session = self.open(&saved).await?;
        let bounds = Bounds::of(session.as_ref(), CATALOG_TIMEOUT);
        let engine = saved.profile.config.engine;
        let work = script(session.as_mut(), engine, kind, schema, object);
        let mut ddl = bounds.run(work).await?;
        let cut = cut(&mut ddl, ANSWER_BYTES);
        Ok(Ddl { ddl, cut })
    }
}

async fn script(
    session: &mut dyn Session,
    engine: Engine,
    kind: Kind,
    schema: &str,
    name: &str,
) -> Result<String, AiError> {
    let script = match kind {
        Kind::Table => table_ddl(engine, session, schema, name, schema).await,
        Kind::View => view_ddl(engine, session, schema, name).await,
        Kind::Index => index_ddl(session, schema, name).await,
        Kind::Sequence => sequence_ddl(engine, session, schema, name).await,
        Kind::Routine => return routine(session, schema, name).await,
    };
    script.map_err(|error| match error {
        CoreError::UnsupportedDdl(engine) => AiError::NoDdl(engine),
        other => other.into(),
    })
}

async fn routine(session: &mut dyn Session, schema: &str, name: &str) -> Result<String, AiError> {
    let routines = session.list_schema(schema).await?.routines;
    let exact = routines.iter().find(|found| routine_name(found) == name);
    let mut overloads = routines.iter().filter(|found| found.name == name);
    let found = match (exact, overloads.next(), overloads.next()) {
        (Some(found), _, _) | (None, Some(found), None) => found,
        (None, None, _) => {
            return Err(CoreError::ObjectNotFound(format!("routine {schema}.{name}")).into());
        }
        (None, Some(_), Some(_)) => {
            return Err(AiError::Refused(
                "several routines have that name; add the arguments, as `list_objects` does",
            ));
        }
    };
    let signature = ddl::routine_signature(schema, &found.name, &found.arguments);
    let source = session.routine_source(&signature).await?;
    Ok(ddl::lowercase_keywords(&source))
}

#[cfg(test)]
mod tests;
