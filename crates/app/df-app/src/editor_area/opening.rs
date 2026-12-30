//! Making a console and what it is listened to for, and docking a tab in the active group.

use gpui_kit::component::dock::{DockPlacement, InsertTarget, Panel, PanelId, panel_handle};
use gpui_kit::component::input::InputEvent;
use gpui_kit::*;

use super::{Console, EditorArea, TextEdited};
use crate::backend::Backend;
use crate::console::{
    CloseRequested, ConsolePanel, Displayed, Reveal, Script, ShowObject, ShowOutput, SourceChosen,
};
use crate::preferences;

impl EditorArea {
    /// Creates a console in the active group, without activating it.
    pub(super) fn add(
        &mut self,
        script: Option<Script>,
        source: Backend,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> u64 {
        let number = self.next_number;
        let panel = self.create(number, script, source, window, cx);
        self.dock_tab(panel, window, cx);
        number
    }

    /// Adds `panel` as the last tab of the active group.
    pub(super) fn dock_tab<P: Panel>(
        &mut self,
        panel: Entity<P>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let active_group = self.active_group(cx).map(|group| group.node);
        let first_group = self.groups(cx).into_iter().next();
        let id = PanelId::from(panel.entity_id());
        self.offer_tab_menu(cx);

        self.dock_area.update(cx, |area, cx| {
            area.set_zoomed_out(window, cx);
            // The area only adds to its first group; a move takes it from there.
            area.add_panel_view(panel_handle(panel), DockPlacement::Center, None, window, cx);
            let (Some(node), Some(first)) = (active_group, first_group) else {
                return;
            };
            if node == first.node {
                return;
            }
            let target = InsertTarget::Tabs {
                node,
                ix: None,
                activate: true,
            };
            area.move_panel(id, target, window, cx);
            if let Some(displayed) = first.displayed {
                area.select_panel(displayed, window, cx);
            }
        });
    }

    pub(super) fn create(
        &mut self,
        number: u64,
        script: Option<Script>,
        source: Backend,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<ConsolePanel> {
        self.explorer
            .update(cx, |explorer, cx| explorer.touch(source.key(), cx));
        let history = self.history.clone();
        let explorer = self.explorer.clone();
        let panel =
            cx.new(|cx| ConsolePanel::new(number, script, source, history, explorer, window, cx));
        let new_tabs = preferences::get(cx).open_results_in_new_tab;
        let output = panel.read(cx).output().clone();
        output.update(cx, |output, cx| {
            output.set_results_in_new_tabs(new_tabs, cx)
        });
        let editor = panel.read(cx).editor().clone();
        let focus_handle = panel.focus_handle(cx);
        let subscriptions = [
            cx.on_focus_in(&focus_handle, window, move |this, _, cx| {
                this.activate(Some(number), cx)
            }),
            cx.subscribe(&panel, move |this, _, _: &Displayed, cx| {
                this.activate_uncovered(number, cx)
            }),
            cx.observe(&editor, |_, _, cx| cx.notify()),
            cx.subscribe(&editor, move |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.emit(TextEdited);
                    this.file_edited(number, cx);
                }
            }),
            // The status bar shows the console's transaction.
            cx.observe(&panel, |_, _, cx| cx.notify()),
            cx.subscribe_in(
                &panel,
                window,
                move |this, _, _: &CloseRequested, window, cx| this.close(number, window, cx),
            ),
            cx.subscribe_in(
                &panel,
                window,
                move |this, _, _: &ShowOutput, window, cx| this.show_output(number, window, cx),
            ),
            cx.subscribe_in(&panel, window, |this, _, show: &ShowObject, window, cx| {
                this.reveal_object(&show.0, window, cx)
            }),
            cx.subscribe_in(&panel, window, move |this, _, _: &Reveal, window, cx| {
                this.reveal(number, window, cx)
            }),
            cx.subscribe_in(
                &panel,
                window,
                move |this, _, chosen: &SourceChosen, window, cx| {
                    this.choose_source(number, &chosen.0, window, cx)
                },
            ),
        ];
        let console = Console {
            panel: panel.clone(),
            file: None,
            _subscriptions: subscriptions,
        };
        self.consoles.insert(number, console);
        self.next_number = self.next_number.max(number + 1);
        panel
    }
}
