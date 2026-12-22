//! Type and domain statements from their definitions.

use df_driver_api::{TypeDefinition, TypeKind};
use df_sql::ddl::{self, Constraint};

use super::order::dependency_order;

/// Creates the schema's types, each after the ones it is built from.
pub fn statements(schema: &str, types: &[TypeDefinition]) -> Vec<String> {
    let dependencies: Vec<Vec<usize>> = types
        .iter()
        .map(|definition| {
            definition
                .depends_on
                .iter()
                .filter_map(|name| types.iter().position(|t| &t.name == name))
                .collect()
        })
        .collect();
    dependency_order(&dependencies)
        .into_iter()
        .map(|index| statement(schema, &types[index]))
        .collect()
}

fn statement(schema: &str, definition: &TypeDefinition) -> String {
    let name = &definition.name;
    match &definition.kind {
        TypeKind::Domain {
            base_type,
            collation,
            default,
            not_null,
            checks,
        } => {
            let checks: Vec<Constraint> = checks
                .iter()
                .map(|(name, definition)| Constraint {
                    name: name.clone(),
                    definition: definition.clone(),
                })
                .collect();
            ddl::create_domain(
                schema,
                name,
                &collated(base_type, collation.as_deref()),
                default.as_deref(),
                *not_null,
                &checks,
            )
        }
        TypeKind::Composite { attributes } => {
            let attributes: Vec<(&str, String)> = attributes
                .iter()
                .map(|a| {
                    let data_type = collated(&a.type_name, a.collation.as_deref());
                    (a.name.as_str(), data_type)
                })
                .collect();
            ddl::create_composite(schema, name, &attributes)
        }
        TypeKind::Enum { labels } => ddl::create_enum(schema, name, labels),
    }
}

fn collated(type_name: &str, collation: Option<&str>) -> String {
    match collation {
        Some(collation) => format!("{type_name} collate {collation}"),
        None => type_name.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use df_driver_api::TypeAttribute;

    use super::*;

    fn definition(name: &str, kind: TypeKind, depends_on: &[&str]) -> TypeDefinition {
        TypeDefinition {
            name: name.to_owned(),
            kind,
            depends_on: depends_on.iter().map(|d| (*d).to_owned()).collect(),
        }
    }

    #[test]
    fn writes_each_kind_of_type() {
        let cases = [
            (
                TypeKind::Domain {
                    base_type: "text".to_owned(),
                    collation: Some("pg_catalog.\"C\"".to_owned()),
                    default: None,
                    not_null: false,
                    checks: vec![("t_check".to_owned(), "CHECK (true)".to_owned())],
                },
                "create domain s.t as text collate pg_catalog.\"C\" \
                 constraint t_check CHECK (true)",
            ),
            (
                TypeKind::Composite {
                    attributes: vec![TypeAttribute {
                        name: "a".to_owned(),
                        type_name: "text".to_owned(),
                        collation: Some("pg_catalog.\"C\"".to_owned()),
                    }],
                },
                "create type s.t as (a text collate pg_catalog.\"C\")",
            ),
            (
                TypeKind::Enum {
                    labels: vec!["x".to_owned()],
                },
                "create type s.t as enum ('x')",
            ),
        ];
        for (kind, expected) in cases {
            assert_eq!(statements("s", &[definition("t", kind, &[])]), [expected]);
        }
    }

    #[test]
    fn creates_a_type_after_the_ones_it_uses() {
        let empty = || TypeKind::Enum { labels: Vec::new() };
        let types = [
            definition("a", empty(), &["b"]),
            definition("b", empty(), &[]),
        ];
        assert_eq!(
            statements("s", &types),
            ["create type s.b as enum ()", "create type s.a as enum ()"]
        );
    }
}
