use df_driver_api::{
    ColumnDefinition, ConstraintDefinition, Engine, IndexDefinition, TableDefinition,
};
use df_sql::ddl::ReferentialAction;

use super::*;

/// `s.t (id int, label text)`.
fn draft() -> TableDraft {
    let mut draft = TableDraft::new("s");
    draft.name = "t".to_owned();
    draft.add(Part::Column);
    for (column, (name, data_type)) in draft
        .columns
        .iter_mut()
        .zip([("id", "int"), ("label", "text")])
    {
        column.name = name.to_owned();
        column.data_type = data_type.to_owned();
    }
    draft
}

/// An index of `s.t` on the server.
pub(super) fn index(name: &str, elements: &str) -> IndexDefinition {
    IndexDefinition {
        schema: "s".to_owned(),
        name: name.to_owned(),
        table: "t".to_owned(),
        unique: false,
        method: "btree".to_owned(),
        elements: elements.to_owned(),
        comment: None,
        tablespace: None,
        clustered: false,
        replica_identity: false,
    }
}

fn script(draft: &TableDraft, engine: Engine) -> String {
    let script = draft.script(engine).expect("an SQL engine");
    script.script().to_owned()
}

#[test]
fn writes_defaults_comments_and_every_key_in_the_engine_s_way() {
    let mut draft = draft();
    draft.comment = "it's".to_owned();
    draft.columns[1].default = "'x'".to_owned();
    draft.columns[1].not_null = true;
    draft.columns[1].comment = "shown".to_owned();
    let (id, label) = (draft.columns[0].id, draft.columns[1].id);
    draft.set_in_primary_key(id, true);
    let unique = draft.add(Part::Key);
    draft.keys[unique].columns = vec![label, id];
    let index = draft.add(Part::Index);
    draft.indexes[index].columns = vec![label];

    assert_eq!(
        script(&draft, Engine::Postgres),
        "create table s.t (\n    id int,\n    label text default 'x' not null,\n    \
         primary key (id),\n    unique (label, id)\n);\n\
         create index t_label_idx on s.t (label);\n\
         comment on table s.t is 'it''s';\n\
         comment on column s.t.label is 'shown';"
    );
    assert_eq!(
        script(&draft, Engine::MariaDb),
        "create table `s`.`t` (\n    `id` int,\n    \
         `label` text not null default 'x' comment 'shown',\n    \
         primary key (`id`),\n    unique (`label`, `id`)\n) comment = 'it''s';\n\
         create index `t_label_idx` on `s`.`t` (`label`);"
    );
    assert!(script(&draft, Engine::SqlServer).contains("[label] text default 'x' not null,"));
    assert!(!script(&draft, Engine::Sqlite).contains("shown"));
}

#[test]
fn keys_and_indexes_follow_a_renamed_column_and_lose_a_removed_one() {
    let mut draft = draft();
    let (id, label) = (draft.columns[0].id, draft.columns[1].id);
    // Ticked from the bottom up: the key follows the rows.
    draft.set_in_primary_key(label, true);
    draft.set_in_primary_key(id, true);
    assert_eq!(draft.keys[0].columns, [id, label]);
    let index = draft.add(Part::Index);
    draft.indexes[index].columns = vec![id];

    draft.columns[0].name = "key".to_owned();
    assert_eq!(draft.column_names(&draft.keys[0].columns), ["key", "label"]);

    draft.remove(Part::Column, 0);
    assert_eq!(draft.keys[0].columns, [label]);
    assert!(draft.indexes[index].columns.is_empty());
    draft.remove(Part::Column, 0);
    assert!(draft.keys.is_empty(), "an empty primary key is no key");
}

#[test]
fn every_list_duplicates_and_reorders() {
    let mut draft = draft();
    draft.set_in_primary_key(draft.columns[0].id, true);

    assert_eq!(draft.duplicate(Part::Column, 0), 1);
    let names: Vec<_> = draft.columns.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["id", "id_2", "label"]);
    assert!(!draft.in_primary_key(draft.columns[1].id));
    assert_eq!(draft.duplicate(Part::Key, 0), 1);
    assert!(!draft.keys[1].primary);
    draft.set_primary_key(1, true);
    assert!(!draft.keys[0].primary);

    assert_eq!(draft.shift(Part::Column, 1, true), Some(2));
    assert_eq!(draft.columns[2].name, "id_2");
    assert_eq!(draft.shift(Part::Column, 0, false), None);
    assert_eq!(draft.shift(Part::Column, 2, true), None);
}

#[test]
fn names_each_field_that_is_blank_or_taken() {
    let mut draft = TableDraft::new("s");
    let found = |draft: &TableDraft| -> Vec<(Option<Part>, Field)> {
        draft.problems().iter().map(|p| (p.part, p.field)).collect()
    };
    assert_eq!(found(&draft), [(None, Field::Name), (None, Field::Columns)]);
    draft.columns[0].default = "0".to_owned();
    assert_eq!(
        found(&draft),
        [
            (None, Field::Name),
            (Some(Part::Column), Field::Name),
            (Some(Part::Column), Field::Type)
        ]
    );

    draft = self::draft();
    draft.columns[1].name = "id".to_owned();
    draft.add(Part::ForeignKey);
    draft.add(Part::Check);
    assert_eq!(
        found(&draft),
        [
            (Some(Part::Column), Field::Name),
            (Some(Part::ForeignKey), Field::Target),
            (Some(Part::ForeignKey), Field::PairColumn(0)),
            (Some(Part::ForeignKey), Field::PairTarget(0)),
            (Some(Part::Check), Field::Expression)
        ]
    );
}

#[test]
fn a_column_nothing_was_typed_in_is_not_part_of_the_table() {
    let mut draft = draft();
    draft.add(Part::Column);

    assert!(draft.problems().is_empty());
    assert_eq!(
        script(&draft, Engine::Postgres),
        "create table s.t (\n    id int,\n    label text\n);"
    );
}

#[test]
fn a_removed_column_takes_the_expression_indexes_that_use_it() {
    let column = |name: &str| ColumnDefinition {
        name: name.to_owned(),
        type_name: "text".to_owned(),
        ..ColumnDefinition::default()
    };
    let definition = TableDefinition {
        columns: vec![column("label"), column("note")],
        indexes: vec![
            index("on_it", "(lower(label))"),
            index("on_another", "(lower(note))"),
            index("in_a_string", "(((note || 'label'::text)))"),
            index("in_its_filter", "(note) WHERE (label IS NOT NULL)"),
        ],
        ..TableDefinition::default()
    };
    let mut draft = TableDraft::of_table(Engine::Postgres, "s", "t", definition).expect("SQL");
    let copy = draft.duplicate(Part::Index, 0);
    assert!(draft.indexes[copy].columns.is_empty());
    draft.remove(Part::Index, copy);

    draft.remove(Part::Column, 0);

    let left: Vec<_> = draft.indexes.iter().map(|i| i.name.as_str()).collect();
    assert_eq!(left, ["on_another", "in_a_string"]);
    assert_eq!(
        script(&draft, Engine::Postgres),
        "drop index s.on_it;\ndrop index s.in_its_filter;\nalter table s.t drop column label;"
    );
}

/// `s.t (a, b)` with the primary key `t_pk (a)`, the unique key `t_u (b)` and the foreign
/// key `t_f (b)` to `s.p (id)`, which says `actions`.
fn keyed(engine: Engine, actions: &str) -> TableDraft {
    let column = |name: &str| ColumnDefinition {
        name: name.to_owned(),
        type_name: "int".to_owned(),
        ..ColumnDefinition::default()
    };
    let constraint = |name: &str, definition: String| ConstraintDefinition {
        name: name.to_owned(),
        references: definition
            .starts_with("FOREIGN")
            .then(|| ("s".to_owned(), "p".to_owned())),
        definition,
    };
    let definition = TableDefinition {
        columns: vec![column("a"), column("b")],
        constraints: vec![
            constraint("t_pk", "PRIMARY KEY (a)".to_owned()),
            constraint("t_u", "UNIQUE (b)".to_owned()),
            constraint(
                "t_f",
                format!("FOREIGN KEY (b) REFERENCES s.p (id){actions}"),
            ),
        ],
        ..TableDefinition::default()
    };
    let draft = TableDraft::of_table(engine, "s", "t", definition).expect("SQL");
    assert_eq!(draft.changes(engine), [], "read is not changed");
    draft
}

#[test]
fn another_action_makes_the_foreign_key_again() {
    let cases = [
        (
            Engine::Postgres,
            "alter table s.t drop constraint t_f;\n\
             alter table s.t add constraint t_f foreign key (b) references s.p (id) \
             on delete set null on update restrict;",
        ),
        (
            Engine::MySql,
            "alter table `s`.`t` drop foreign key `t_f`;\n\
             alter table `s`.`t` add constraint `t_f` foreign key (`b`) \
             references `s`.`p` (`id`) on delete set null on update restrict;",
        ),
        (
            Engine::SqlServer,
            "alter table [s].[t] drop constraint [t_f];\n\
             alter table [s].[t] add constraint [t_f] foreign key ([b]) \
             references [s].[p] ([id]) on delete set null on update restrict;",
        ),
    ];
    for (engine, expected) in cases {
        let mut draft = keyed(engine, " ON DELETE CASCADE ON UPDATE RESTRICT");
        let key = &mut draft.foreign_keys[0];
        assert_eq!(key.on_delete, Some(ReferentialAction::Cascade));
        assert_eq!(key.on_update, Some(ReferentialAction::Restrict));
        key.on_delete = Some(ReferentialAction::SetNull);
        assert_eq!(script(&draft, engine), expected);
    }
}

#[test]
fn a_key_with_only_another_name_is_renamed_where_the_engine_can() {
    let cases = [
        (
            Engine::Postgres,
            "alter table s.t rename constraint t_u to one;\n\
             alter table s.t rename constraint t_f to to_p;",
        ),
        (
            Engine::MariaDb,
            "alter table `s`.`t` drop foreign key `t_f`;\n\
             alter table `s`.`t` rename index `t_u` to `one`;\n\
             alter table `s`.`t` add constraint `to_p` foreign key (`b`) \
             references `s`.`p` (`id`);",
        ),
        (
            Engine::SqlServer,
            "exec sp_rename N'[s].[t_u]', N'one', 'OBJECT';\n\
             exec sp_rename N'[s].[t_f]', N'to_p', 'OBJECT';",
        ),
    ];
    for (engine, expected) in cases {
        let mut draft = keyed(engine, "");
        draft.keys[1].name = "one".to_owned();
        draft.foreign_keys[0].name = "to_p".to_owned();
        assert_eq!(script(&draft, engine), expected);
    }

    // With another column too it is made again, and without a name the server names it.
    let mut draft = keyed(Engine::Postgres, "");
    draft.keys[0].name = "id".to_owned();
    draft.keys[0].columns = vec![draft.columns[1].id];
    draft.keys[1].name = String::new();
    assert_eq!(
        script(&draft, Engine::Postgres),
        "alter table s.t drop constraint t_pk;\nalter table s.t drop constraint t_u;\n\
         alter table s.t add constraint id primary key (b);\nalter table s.t add unique (b);"
    );
}

#[test]
fn names_of_keys_can_swap_but_not_be_taken_twice() {
    let mut draft = keyed(Engine::Postgres, "");
    draft.keys[0].name = "t_u".to_owned();
    let taken = |draft: &TableDraft| {
        let problems = draft.problems();
        problems
            .iter()
            .any(|p| (p.part, p.field) == (Some(Part::Key), Field::Name))
    };
    assert!(taken(&draft));
    draft.keys[1].name = "t_pk".to_owned();
    assert!(!taken(&draft));
    assert_eq!(
        script(&draft, Engine::Postgres),
        "alter table s.t rename constraint t_pk to t_pk_old;\n\
         alter table s.t rename constraint t_u to t_pk;\n\
         alter table s.t rename constraint t_pk_old to t_u;"
    );
}

#[test]
fn a_removed_column_takes_its_pair_and_brings_it_back() {
    let mut draft = keyed(Engine::Postgres, " ON DELETE CASCADE DEFERRABLE");
    let locked = draft.foreign_keys[0]
        .server
        .as_ref()
        .and_then(|s| s.locked.as_ref());
    assert!(locked.is_some(), "more is said than the draft can hold");

    draft = keyed(Engine::Postgres, "");
    let a = draft.columns[0].id;
    draft.foreign_keys[0].pairs.push(DraftPair {
        column: Some(a),
        target: "other".to_owned(),
    });
    draft.remove(Part::Column, 1);
    let targets = |draft: &TableDraft| -> Vec<String> {
        let pairs = draft.foreign_keys[0].pairs.iter();
        pairs.map(|pair| pair.target.clone()).collect()
    };
    assert_eq!(targets(&draft), ["other"]);

    draft = keyed(Engine::Postgres, "");
    draft.remove(Part::Column, 1);
    assert_eq!(draft.foreign_keys, [], "none of its columns is left");
    draft.restore(Part::Column, 1);
    draft.restore(Part::ForeignKey, 0);
    assert_eq!(targets(&draft), ["id"]);
    assert_eq!(
        draft.changes(Engine::Postgres).len(),
        1,
        "the unique key is still gone"
    );
}
