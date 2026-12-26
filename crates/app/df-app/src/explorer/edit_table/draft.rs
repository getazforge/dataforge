//! The pending edits of a table's columns, in the order the user made them. A column is
//! told apart by the id of its row, so that each change names it as it is called by then.

use df_core::{Column, TableChange};

#[derive(Debug)]
enum Edit {
    Rename { id: usize, name: String },
    Retype { id: usize, data_type: String },
    Drop { id: usize },
    Add { id: usize, column: Column },
}

#[derive(Debug, Default)]
pub(super) struct Draft {
    /// Name and type of each column the server has; its index is its row's id.
    columns: Vec<(String, String)>,
    edits: Vec<Edit>,
}

fn blank(text: &str) -> bool {
    text.trim().is_empty()
}

impl Draft {
    pub fn new(columns: Vec<(String, String)>) -> Self {
        Self {
            columns,
            edits: Vec::new(),
        }
    }

    pub fn is_pending(&self) -> bool {
        !self.edits.is_empty()
    }

    pub fn is_dropped(&self, id: usize) -> bool {
        self.edits
            .iter()
            .any(|edit| matches!(edit, Edit::Drop { id: of } if *of == id))
    }

    /// Adds an unnamed column.
    pub fn add(&mut self, id: usize) {
        let column = Column {
            name: String::new(),
            data_type: String::new(),
            not_null: false,
        };
        self.edits.push(Edit::Add { id, column });
    }

    /// Forgets a column that was added.
    pub fn remove(&mut self, id: usize) {
        self.edits
            .retain(|edit| !matches!(edit, Edit::Add { id: of, .. } if *of == id));
    }

    pub fn drop_column(&mut self, id: usize) {
        self.edits.push(Edit::Drop { id });
    }

    pub fn restore(&mut self, id: usize) {
        self.edits
            .retain(|edit| !matches!(edit, Edit::Drop { id: of } if *of == id));
    }

    fn added(&mut self, id: usize) -> Option<&mut Column> {
        self.edits.iter_mut().find_map(|edit| match edit {
            Edit::Add { id: of, column } if *of == id => Some(column),
            _ => None,
        })
    }

    /// The name of an existing column once the first `count` edits are made.
    fn name_after(&self, id: usize, count: usize) -> &str {
        self.edits[..count]
            .iter()
            .rev()
            .find_map(|edit| match edit {
                Edit::Rename { id: of, name } if *of == id => Some(name.as_str()),
                _ => None,
            })
            .unwrap_or(&self.columns[id].0)
    }

    /// Typing goes into one rename while nothing else is edited in between, or while the
    /// name is left blank. A later one is a rename of its own, since what was done in
    /// between may depend on the name the column had then.
    pub fn set_name(&mut self, id: usize, value: &str) {
        if let Some(column) = self.added(id) {
            column.name = value.to_owned();
            return;
        }
        let last = self.edits.len().checked_sub(1);
        let open = self
            .edits
            .iter()
            .enumerate()
            .rev()
            .find_map(|(index, edit)| match edit {
                Edit::Rename { id: of, name } if *of == id => Some((index, blank(name))),
                _ => None,
            })
            .filter(|&(index, unnamed)| unnamed || Some(index) == last);
        let index = open.map(|(index, _)| index);
        let before = self.name_after(id, index.unwrap_or(self.edits.len()));
        let unchanged = value == before;
        let name = value.to_owned();
        match index {
            Some(index) if unchanged => {
                self.edits.remove(index);
            }
            Some(index) => self.edits[index] = Edit::Rename { id, name },
            None if unchanged => {}
            None => self.edits.push(Edit::Rename { id, name }),
        }
    }

    /// A column has one retype, where it was first made: no other change depends on a
    /// type.
    pub fn set_type(&mut self, id: usize, value: &str) {
        if let Some(column) = self.added(id) {
            column.data_type = value.to_owned();
            return;
        }
        let index = self
            .edits
            .iter()
            .position(|edit| matches!(edit, Edit::Retype { id: of, .. } if *of == id));
        let unchanged = value == self.columns[id].1;
        let data_type = value.to_owned();
        match index {
            Some(index) if unchanged => {
                self.edits.remove(index);
            }
            Some(index) => self.edits[index] = Edit::Retype { id, data_type },
            None if unchanged => {}
            None => self.edits.push(Edit::Retype { id, data_type }),
        }
    }

    pub fn set_not_null(&mut self, id: usize, not_null: bool) {
        if let Some(column) = self.added(id) {
            column.not_null = not_null;
        }
    }

    /// `None` while a name or a type is blank.
    pub fn changes(&self) -> Option<Vec<TableChange>> {
        let mut changes = Vec::with_capacity(self.edits.len());
        for (index, edit) in self.edits.iter().enumerate() {
            let now = |id| self.name_after(id, index).to_owned();
            let change = match edit {
                Edit::Rename { id, name } => {
                    if blank(name) {
                        return None;
                    }
                    let (old, new_name) = (now(*id), name.clone());
                    if old == new_name {
                        continue;
                    }
                    TableChange::RenameColumn {
                        name: old,
                        new_name,
                    }
                }
                Edit::Retype { id, data_type } => {
                    if blank(data_type) {
                        return None;
                    }
                    TableChange::RetypeColumn {
                        name: now(*id),
                        data_type: data_type.clone(),
                    }
                }
                Edit::Drop { id } => TableChange::DropColumn { name: now(*id) },
                Edit::Add { column, .. } => {
                    if blank(&column.name) || blank(&column.data_type) {
                        return None;
                    }
                    TableChange::AddColumn(column.clone())
                }
            };
            changes.push(change);
        }
        Some(changes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft() -> Draft {
        let column = |name: &str| (name.to_owned(), "int".to_owned());
        Draft::new(vec![column("a"), column("b")])
    }

    fn rename(name: &str, new_name: &str) -> TableChange {
        TableChange::RenameColumn {
            name: name.to_owned(),
            new_name: new_name.to_owned(),
        }
    }

    #[test]
    fn swaps_two_names_through_a_third() {
        let mut draft = draft();
        draft.set_name(0, "tmp");
        draft.set_name(1, "a");
        draft.set_name(0, "b");

        assert_eq!(
            draft.changes(),
            Some(vec![
                rename("a", "tmp"),
                rename("b", "a"),
                rename("tmp", "b")
            ])
        );
    }

    #[test]
    fn a_name_left_blank_is_filled_by_the_same_rename() {
        let mut draft = draft();
        draft.set_name(0, "");
        draft.drop_column(1);
        assert_eq!(draft.changes(), None);
        draft.set_name(0, "c");

        let dropped = TableChange::DropColumn {
            name: "b".to_owned(),
        };
        assert_eq!(draft.changes(), Some(vec![rename("a", "c"), dropped]));
    }

    #[test]
    fn typing_the_server_s_name_and_type_back_leaves_nothing_pending() {
        let mut draft = draft();
        draft.set_name(0, "c");
        draft.set_name(0, "a");
        draft.set_type(0, "text");
        draft.set_type(1, "text");
        draft.set_type(0, "int");
        draft.set_type(1, "int");

        assert!(!draft.is_pending());
    }
}
