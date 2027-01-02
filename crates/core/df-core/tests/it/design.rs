//! Changing a table through its draft on a real server: every part is added to a table
//! read from the server, read back, then removed and read back again. Each engine's module
//! sets the tables up and calls this.

use df_core::{
    ConfirmAnswer, DraftCheck, DraftColumn, DraftPair, Identity, Part, QueryTab, ReferentialAction,
    TableDraft, referential_actions,
};
use df_driver_api::{Engine, Session};

use crate::failed_commit::value;

/// The statements that make the two tables: `parent`, and the one changed, `table`, with
/// a column of every kind of change and a check on `qty`.
pub fn setup(schema: &str, parent: &str, table: &str) -> [String; 2] {
    [
        format!("create table {schema}.{parent} (id int primary key)"),
        format!(
            "create table {schema}.{table} (id int not null, name varchar(20), \
             qty int default 1 check (qty > 0), parent int)"
        ),
    ]
}

pub struct Design<'a> {
    pub engine: Engine,
    /// Reads the table; `tab` runs the script on a session of its own.
    pub catalog: &'a mut dyn Session,
    pub tab: &'a mut QueryTab,
    pub schema: &'a str,
    pub parent: &'a str,
    pub table: &'a str,
}

impl Design<'_> {
    async fn read(&mut self) -> TableDraft {
        let found = self.catalog.table_definition(self.schema, self.table).await;
        let definition = found.expect("reads").expect("the table is there");
        TableDraft::of_table(self.engine, self.schema, self.table, definition).expect("SQL")
    }

    /// Runs the script of the draft and reads the table again.
    async fn apply(&mut self, draft: TableDraft) -> TableDraft {
        assert_eq!(draft.problems(), []);
        let confirmation = draft.script(self.engine).expect("the engine takes it");
        let script = confirmation.script().to_owned();
        let run = confirmation
            .answer(ConfirmAnswer::Run, self.tab)
            .await
            .expect("confirmed");
        assert!(run.first_error().is_none(), "{script}: {:?}", run.summary());
        self.read().await
    }

    pub async fn change_every_part(mut self) {
        let mut draft = self.read().await;
        assert_eq!(draft.changes(self.engine), [], "read is not changed");

        let id = column(&draft, "id").id;
        let name = column(&draft, "name").id;
        let qty = column(&draft, "qty").id;
        let parent = column(&draft, "parent").id;
        for found in &mut draft.columns {
            if found.id == name {
                found.not_null = true;
            }
            if found.id == qty {
                found.name = "amount".to_owned();
                found.default = "2".to_owned();
            }
        }
        draft.remove(Part::Check, 0);
        draft.set_in_primary_key(id, true);
        let unique = draft.add(Part::Key);
        draft.keys[unique].name = format!("{}_u", self.table);
        draft.keys[unique].columns = vec![name];
        let key = draft.add(Part::ForeignKey);
        draft.foreign_keys[key].name = format!("{}_f", self.table);
        draft.foreign_keys[key].ref_table = self.parent.to_owned();
        draft.foreign_keys[key].on_delete = Some(ReferentialAction::Cascade);
        draft.foreign_keys[key].pairs = vec![DraftPair {
            column: Some(parent),
            target: "id".to_owned(),
        }];
        let index = draft.add(Part::Index);
        draft.indexes[index].name = format!("{}_i", self.table);
        draft.indexes[index].columns = vec![qty, parent];

        let draft = self.apply(draft).await;
        assert!(column(&draft, "name").not_null);
        assert!(column(&draft, "amount").default.contains('2'));
        let keys: Vec<_> = draft
            .keys
            .iter()
            .map(|key| (key.primary, draft.column_names(&key.columns)))
            .collect();
        assert_eq!(keys, [(true, names(&["id"])), (false, names(&["name"]))]);
        assert_eq!(draft.foreign_keys.len(), 1);
        assert_eq!(draft.foreign_keys[0].ref_table, self.parent);
        let index = format!("{}_i", self.table);
        assert!(draft.indexes.iter().any(|found| found.name == index));
        assert_eq!(draft.checks, []);

        let mut draft = self.change_names_and_actions(draft).await;
        while !draft.keys.is_empty() {
            draft.remove(Part::Key, 0);
        }
        draft.remove(Part::ForeignKey, 0);
        let at = draft.indexes.iter().position(|found| found.name == index);
        draft.remove(Part::Index, at.expect("listed"));
        for found in &mut draft.columns {
            found.not_null &= found.name != "name";
            if found.name == "amount" {
                found.default.clear();
            }
        }
        draft.checks.push(DraftCheck {
            expression: "amount > 0".to_owned(),
            server: None,
        });

        let draft = self.apply(draft).await;
        assert!(!column(&draft, "name").not_null);
        assert_eq!(column(&draft, "amount").default, "");
        assert_eq!(draft.keys, []);
        assert_eq!(draft.foreign_keys, []);
        assert!(!draft.indexes.iter().any(|found| found.name == index));
        assert_eq!(draft.checks.len(), 1);
    }

    /// Renames the unique and the foreign key, and gives the latter each action the
    /// engine has and then none.
    async fn change_names_and_actions(&mut self, mut draft: TableDraft) -> TableDraft {
        let key = &draft.foreign_keys[0];
        assert_eq!(key.name, format!("{}_f", self.table));
        assert_eq!(key.on_delete, Some(ReferentialAction::Cascade));
        assert_eq!(key.on_update, None);
        assert_eq!(draft.keys[1].name, format!("{}_u", self.table));

        let (unique, foreign) = (format!("{}_u2", self.table), format!("{}_f2", self.table));
        draft.keys[1].name.clone_from(&unique);
        draft.foreign_keys[0].name.clone_from(&foreign);
        let mut draft = self.apply(draft).await;
        assert_eq!(draft.keys[1].name, unique);
        assert_eq!(draft.foreign_keys[0].name, foreign);

        // Two at a time, one for each event: a server can take seconds per statement.
        for actions in referential_actions(self.engine)[1..].chunks(2) {
            let expected = (actions.first().copied(), actions.last().copied());
            let key = &mut draft.foreign_keys[0];
            (key.on_delete, key.on_update) = expected;
            draft = self.apply(draft).await;
            let key = &draft.foreign_keys[0];
            assert_eq!((key.on_delete, key.on_update), expected);
        }
        draft.foreign_keys[0].on_delete = None;
        draft.foreign_keys[0].on_update = None;
        draft = self.apply(draft).await;
        assert_eq!(draft.foreign_keys[0].on_delete, None);
        draft
    }

    /// Gives the column `id`, the primary key of a table with a row, an identity, takes it
    /// away again, and adds a column with one. SQL Server can only do the last.
    pub async fn number_columns(mut self) {
        let engine = self.engine;
        let mut draft = self.read().await;
        let identity = |start: &str, step: &str| {
            let options = engine == Engine::Postgres || engine == Engine::SqlServer;
            let number = |value: &str| if options { value } else { "" }.to_owned();
            Identity {
                start: number(start),
                step: number(step),
                ..Identity::default()
            }
        };
        let at = |draft: &TableDraft, name: &str| {
            let found = draft.columns.iter().position(|found| found.name == name);
            found.expect("listed")
        };
        if engine != Engine::SqlServer {
            let id = at(&draft, "id");
            draft.set_identity(engine, id, Some(identity("10", "5")));
            draft = self.apply(draft).await;
            let found = draft.columns[id].identity.clone().expect("an identity");
            let expected = identity("10", "5");
            assert_eq!(
                (&found.start, &found.step),
                (&expected.start, &expected.step)
            );
            assert_eq!(draft.changes(engine), [], "read is not changed");

            if engine == Engine::Postgres {
                let to = Identity {
                    always: true,
                    start: "20".to_owned(),
                    step: "-2".to_owned(),
                    minimum: "-50".to_owned(),
                    maximum: "50".to_owned(),
                };
                draft.columns[id].identity = Some(to.clone());
                draft = self.apply(draft).await;
                assert_eq!(draft.columns[id].identity, Some(to));
                draft.columns[id].identity = Some(Identity::default());
                draft = self.apply(draft).await;
                let found = draft.columns[id].identity.clone().expect("an identity");
                assert_eq!((&*found.minimum, &*found.start), ("1", "1"));
            }
            draft.set_identity(engine, id, None);
            draft = self.apply(draft).await;
            assert_eq!(draft.columns[id].identity, None);
            assert!(draft.columns[id].not_null);
        }

        draft.remove(Part::Key, 0);
        let added = draft.add(Part::Column);
        draft.columns[added].name = "number".to_owned();
        draft.columns[added].data_type = "int".to_owned();
        draft.set_identity(engine, added, Some(identity("7", "3")));
        draft.set_in_primary_key(draft.columns[added].id, true);
        let draft = self.apply(draft).await;
        let found = column(&draft, "number")
            .identity
            .clone()
            .expect("an identity");
        let expected = identity("7", "3");
        assert_eq!(
            (&found.start, &found.step),
            (&expected.start, &expected.step)
        );
        assert!(draft.in_primary_key(column(&draft, "number").id));
    }

    /// Makes `edit` to a table whose primary key is `id`, an `auto_increment` column, and
    /// says whether `id` is there after it and still is one, which then gives the next row
    /// the number 4: 3 was the last one's, deleted by [`numbered_setup`].
    pub async fn change_numbered_key(mut self, edit: fn(&mut TableDraft)) -> Option<bool> {
        let mut draft = self.read().await;
        assert!(column(&draft, "id").identity.is_some());
        edit(&mut draft);
        let draft = self.apply(draft).await;
        assert_eq!(draft.changes(self.engine), [], "read is not changed");
        let mut columns = draft.columns.iter();
        let id = columns.find(|found| found.name == "id");
        let numbered = id.map(|id| id.identity.is_some());
        if numbered == Some(true) {
            let table = format!("{}.{}", self.schema, self.table);
            let insert = format!("insert into {table} (n) values (40)");
            self.catalog.execute(&insert, 0).await.expect("inserts");
            let last = value(self.catalog, &format!("select max(id) from {table}")).await;
            assert_eq!(last, "4", "the number of a deleted row is not used again");
        }
        numbered
    }

    /// Removes the column `name` of a table with the index `by_name` on an expression.
    pub async fn remove_an_indexed_column(mut self) {
        let mut draft = self.read().await;
        let indexed = |draft: &TableDraft| draft.indexes.iter().any(|i| i.name == "by_name");
        assert!(indexed(&draft));
        let at = draft.columns.iter().position(|found| found.name == "name");
        draft.remove(Part::Column, at.expect("listed"));
        assert!(!indexed(&draft), "the draft says the index goes");

        let draft = self.apply(draft).await;
        assert!(!indexed(&draft));
        assert!(!draft.columns.iter().any(|found| found.name == "name"));
    }
}

fn column<'d>(draft: &'d TableDraft, name: &str) -> &'d DraftColumn {
    let found = draft.columns.iter().find(|column| column.name == name);
    found.unwrap_or_else(|| panic!("no column {name}"))
}

fn names(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

/// An edit, what it does, and what [`Design::change_numbered_key`] says after it.
type NumberedKeyEdit = (&'static str, fn(&mut TableDraft), Option<bool>);

/// Edits that take the key of `id` away, in a table made by [`numbered_setup`].
pub const NUMBERED_KEY_EDITS: [NumberedKeyEdit; 6] = [
    (
        "remove the column",
        |draft| draft.remove(Part::Column, 0),
        None,
    ),
    (
        "lead a longer key",
        |draft| draft.set_in_primary_key(draft.columns[1].id, true),
        Some(true),
    ),
    (
        "lead a longer key with a wider type",
        |draft| {
            draft.columns[0].data_type = "bigint".to_owned();
            draft.set_in_primary_key(draft.columns[1].id, true);
        },
        Some(true),
    ),
    (
        "move the key and lead a unique one",
        |draft| {
            draft.keys[0].columns = vec![draft.columns[1].id];
            let unique = draft.add(Part::Key);
            draft.keys[unique].columns = vec![draft.columns[0].id];
        },
        Some(true),
    ),
    (
        "move the key",
        |draft| draft.keys[0].columns = vec![draft.columns[1].id],
        Some(false),
    ),
    (
        "come second in the key",
        |draft| draft.keys[0].columns = vec![draft.columns[1].id, draft.columns[0].id],
        Some(false),
    ),
];

/// The statements that make `table` anew, with two rows and a third deleted, and `id`
/// numbered by its key.
pub fn numbered_setup(table: &str) -> [String; 4] {
    [
        format!("drop table if exists {table}"),
        format!("create table {table} (id int auto_increment primary key, n int not null)"),
        format!("insert into {table} (n) values (10), (20), (30)"),
        format!("delete from {table} where n = 30"),
    ]
}
