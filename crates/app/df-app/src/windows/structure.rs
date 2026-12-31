//! The structure compare windows, one for each pair of schemas.

use gpui_kit::*;

use super::tool_window::ToolWindow;
use super::{CloseRequested, Windows};
use crate::backend::SourceKey;
use crate::explorer::CompareRequested;
use crate::structure_compare::{ScriptRequested, StructureApplied, StructureCompare};

/// A source and two of its schemas, in the order of their names: they can be swapped.
type Pair = (SourceKey, [String; 2]);

pub(super) struct Structure {
    number: usize,
    pair: Pair,
    pub window: ToolWindow<StructureCompare>,
}

impl Windows {
    /// Opens the compare asked for, or shows the window that has the same two schemas.
    pub fn compare_structure(&mut self, requested: &CompareRequested, cx: &mut Context<Self>) {
        let CompareRequested {
            backend,
            origin,
            target,
        } = requested.clone();
        let mut schemas = [origin.clone(), target.clone()];
        schemas.sort();
        let pair = (backend.key(), schemas);
        if let Some(open) = self.structures.iter_mut().find(|kept| kept.pair == pair) {
            if !open.window.lost {
                return open.window.show(cx);
            }
            let number = open.number;
            self.close_structure(number, cx);
        }

        let number = self.next_number;
        self.next_number += 1;
        let source = pair.0;
        let window = ToolWindow::open(
            move |windows| {
                let mut structures = windows.structures.iter_mut();
                let kept = structures.find(|kept| kept.number == number)?;
                Some(&mut kept.window)
            },
            self.structures.len(),
            move |window, cx| {
                cx.new(|cx| StructureCompare::new(backend, origin, target, window, cx))
            },
            move |panel, _, cx| {
                vec![
                    cx.subscribe(panel, move |this, panel, _: &CloseRequested, cx| {
                        // Its script has to end first, which Cancel sees to.
                        if !panel.read(cx).is_running() {
                            this.close_structure(number, cx);
                        }
                    }),
                    cx.subscribe(panel, move |this, _, changed: &StructureApplied, cx| {
                        let schema = changed.0.clone();
                        this.explorer.update(cx, |explorer, cx| {
                            explorer.list_schema(source, schema, cx);
                        });
                        this.close_structure(number, cx);
                    }),
                    cx.subscribe(panel, move |this, panel, script: &ScriptRequested, cx| {
                        let source = panel.read(cx).backend().clone();
                        let (editors, script) = (this.editors.clone(), script.0.clone());
                        // Fails only while the main window goes.
                        let _ = this.main.update(cx, |_, window, cx| {
                            window.activate_window();
                            editors.update(cx, |editors, cx| {
                                editors.open_script(script, source, window, cx);
                            });
                        });
                        this.close_structure(number, cx);
                    }),
                ]
            },
            self.config_dir.as_deref(),
            cx,
        );
        self.structures.push(Structure {
            number,
            pair,
            window,
        });
    }

    #[cfg(test)]
    pub fn structures(&self) -> Vec<Entity<StructureCompare>> {
        let panels = self.structures.iter();
        panels
            .filter_map(|kept| kept.window.view().cloned())
            .collect()
    }

    fn close_structure(&mut self, number: usize, cx: &mut Context<Self>) {
        let mut kept = self.structures.iter();
        if let Some(at) = kept.position(|kept| kept.number == number) {
            let structure = self.structures.remove(at);
            structure.window.close(self.config_dir.as_deref(), cx);
        }
    }
}
