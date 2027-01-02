//! The table designer windows, one for each table being changed and one for each new one.
//! One with changes asks before it closes.

use std::rc::Rc;

use gpui_kit::component::WindowExt;
use gpui_kit::*;

use super::tool_window::{ToolWindow, subscribe_in};
use super::{CloseRequested, ScriptRequested, Windows};
use crate::backend::SourceKey;
use crate::data_sources::Then;
use crate::editor_area::ask_about_pending;
use crate::explorer::DesignerRequested;
use crate::table_designer::{TableApplied, TableDesigner, Target};

/// Which table of the server a designer changes: its source, schema and name there.
type Table = (SourceKey, String, String);

pub(super) struct Designer {
    number: usize,
    /// `None` for a new table.
    table: Option<Table>,
    pub window: ToolWindow<TableDesigner>,
}

impl Designer {
    /// Whether it shows no table, and never will.
    fn is_useless(&self, cx: &App) -> bool {
        let unread = |panel: &Entity<TableDesigner>| panel.read(cx).is_unread();
        self.window.lost || self.window.view().is_some_and(unread)
    }
}

impl Windows {
    /// Opens the designer asked for. A table already open in one is shown there.
    pub fn open_designer(&mut self, requested: &DesignerRequested, cx: &mut Context<Self>) {
        let DesignerRequested {
            backend,
            schema,
            target,
        } = requested;
        let (table, add) = match target {
            Target::New => (None, None),
            Target::Table { name, add } => {
                (Some((backend.key(), schema.clone(), name.clone())), *add)
            }
        };
        let open = self
            .designers
            .iter()
            .position(|designer| table.is_some() && designer.table == table);
        if let Some(at) = open {
            let designer = &mut self.designers[at];
            if !designer.is_useless(cx) {
                designer.window.show(cx);
                if let Some(part) = add {
                    designer.window.when_open(
                        move |panel, window, cx| {
                            panel.update(cx, |panel, cx| panel.add_part(part, window, cx));
                        },
                        cx,
                    );
                }
                return;
            }
            let number = designer.number;
            self.remove_designer(number, cx);
        }

        let number = self.next_number;
        self.next_number += 1;
        let (backend, schema, target) = (backend.clone(), schema.clone(), target.clone());
        let window = ToolWindow::open(
            move |windows| Some(&mut windows.designer(number)?.window),
            self.designers.len(),
            move |window, cx| cx.new(|cx| TableDesigner::new(backend, &schema, target, window, cx)),
            move |panel, window, cx| {
                vec![
                    subscribe_in(
                        panel,
                        window,
                        move |this, panel, _: &CloseRequested, window, cx| {
                            let panel = panel.read(cx);
                            if panel.is_running() {
                                // Its script has to end first, which Cancel sees to.
                                return;
                            }
                            if panel.has_changes() {
                                this.ask_about_design(number, None, window, cx);
                            } else {
                                this.remove_designer(number, cx);
                            }
                        },
                        cx,
                    ),
                    cx.subscribe(panel, move |this, panel, applied: &TableApplied, cx| {
                        let source = panel.read(cx).backend().key();
                        this.explorer.update(cx, |explorer, cx| {
                            explorer.list_schema(source, applied.0.clone(), cx);
                        });
                        this.remove_designer(number, cx);
                    }),
                    cx.subscribe(panel, move |this, panel, script: &ScriptRequested, cx| {
                        let source = panel.read(cx).backend().clone();
                        this.open_script(script.0.clone(), source, cx);
                    }),
                ]
            },
            self.config_dir.as_deref(),
            cx,
        );
        self.designers.push(Designer {
            number,
            table,
            window,
        });
    }

    #[cfg(test)]
    pub fn designers(&self) -> Vec<Entity<TableDesigner>> {
        let panels = self.designers.iter();
        panels
            .filter_map(|kept| kept.window.view().cloned())
            .collect()
    }

    fn designer(&mut self, number: usize) -> Option<&mut Designer> {
        self.designers.iter_mut().find(|kept| kept.number == number)
    }

    /// Whether closing the designers would lose nothing. Otherwise the first that would
    /// asks, and `then` runs once it has been let go.
    pub(super) fn designs_let_close(&mut self, then: &Then, cx: &mut Context<Self>) -> bool {
        let changed = |panel: &Entity<TableDesigner>| panel.read(cx).has_changes();
        let mut designers = self.designers.iter_mut();
        let Some(designer) = designers.find(|kept| kept.window.view().is_some_and(changed)) else {
            return true;
        };
        let (number, windows, then) = (designer.number, cx.weak_entity(), then.clone());
        designer.window.when_open(
            move |_, window, cx| {
                window.activate_window();
                // Fails only once the main window has gone.
                let _ = windows.update(cx, |windows, cx| {
                    windows.ask_about_design(number, Some(then), window, cx);
                });
            },
            cx,
        );
        false
    }

    /// Asks whether to drop the changes, which closes the window and goes on with `then`.
    fn ask_about_design(
        &mut self,
        number: usize,
        then: Option<Then>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The question on screen, perhaps this same one, is answered first.
        if window.has_active_dialog(cx) {
            return;
        }
        let Some(panel) = self.designer(number).and_then(|kept| kept.window.view()) else {
            return;
        };
        let question = format!("{} has pending changes", panel.read(cx).name());
        let windows = cx.entity();
        let discard = move |window: &mut Window, cx: &mut App| {
            windows.update(cx, |windows, cx| windows.remove_designer(number, cx));
            if let Some(then) = &then {
                then(window, cx);
            }
        };
        ask_about_pending(question, Rc::new(discard), window, cx);
    }

    fn remove_designer(&mut self, number: usize, cx: &mut Context<Self>) {
        let mut kept = self.designers.iter();
        if let Some(at) = kept.position(|kept| kept.number == number) {
            let designer = self.designers.remove(at);
            designer.window.close(self.config_dir.as_deref(), cx);
        }
    }
}
