//! How the window looks: the tools, the two trees, the script or the DDL under them, and
//! the buttons at the bottom.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Editor, EditorState};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Sizable, h_flex, v_flex};
use gpui_kit::*;

use super::tree::MIDDLE;
use super::{Foot, Reading, StructureCompare};
use crate::dialog::message;
use crate::icons::icon_button;
use crate::windows::WindowView;

/// How much of the window the script takes.
const FOOT_HEIGHT: DefiniteLength = relative(0.35);

impl Focusable for StructureCompare {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl WindowView for StructureCompare {
    const NAME: &'static str = "structure_compare";
    const SIZE: Size<Pixels> = size(px(1000.), px(800.));

    fn title(&self) -> SharedString {
        let source = self.backend.source_name();
        format!("Compare {} with {} [{source}]", self.target, self.origin).into()
    }

    fn take_focus(&self, window: &mut Window, cx: &mut App) {
        self.tree_focus.focus(window, cx);
    }
}

impl StructureCompare {
    fn tools(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let done = self.comparison().is_some();
        let compare = if matches!(self.reading, Reading::Comparing { .. }) {
            icon_button("compare-stop", IconName::Square, "Stop")
                .icon(Icon::new(IconName::Square).text_color(cx.theme().danger))
                .on_click(cx.listener(|this, _, window, cx| this.stop(window, cx)))
        } else {
            icon_button("compare-again", IconName::RefreshCw, "Compare")
                .disabled(self.running)
                .on_click(cx.listener(|this, _, window, cx| this.compare(window, cx)))
        };
        h_flex()
            .flex_none()
            .gap_0p5()
            .p_1p5()
            .child(compare)
            .child(
                icon_button("compare-swap", IconName::ArrowLeftRight, "Swap")
                    .disabled(self.running)
                    .on_click(cx.listener(|this, _, window, cx| this.swap(window, cx))),
            )
            .child(
                icon_button("compare-expand", IconName::ChevronsUpDown, "Expand all")
                    .disabled(!done)
                    .on_click(cx.listener(|this, _, window, cx| this.expand_all(window, cx))),
            )
            .child(
                icon_button("compare-collapse", IconName::ChevronsDownUp, "Collapse all")
                    .disabled(!done)
                    .on_click(cx.listener(|this, _, window, cx| this.collapse_all(window, cx))),
            )
            .child(div().flex_1())
            .child(
                h_flex()
                    .gap_4()
                    .child(
                        Checkbox::new("compare-drops")
                            .label("Include drops")
                            .checked(self.drops)
                            .disabled(self.running)
                            .on_click(cx.listener(|this, &on, window, cx| {
                                this.drops = on;
                                this.error = None;
                                this.show_script(window, cx);
                            })),
                    )
                    .child(
                        Checkbox::new("compare-identical")
                            .label("Show identical")
                            .checked(self.show_identical)
                            .on_click(cx.listener(|this, &on, window, cx| {
                                this.show_identical = on;
                                this.show_rows(window, cx);
                            })),
                    ),
            )
    }

    fn sides(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let muted = cx.theme().muted_foreground;
        let side = |name: &'static str, schema: &str| {
            h_flex()
                .flex_1()
                .min_w_0()
                .gap_1p5()
                .child(div().flex_none().text_color(muted).child(name))
                .child(div().min_w_0().truncate().child(schema.to_owned()))
        };
        h_flex()
            .flex_none()
            .px_2()
            .py_1()
            .border_y_1()
            .border_color(cx.theme().border)
            .child(side("Origin", &self.origin))
            .child(h_flex().flex_none().w(MIDDLE).children(self.tick_all(cx)))
            .child(side("Target", &self.target))
    }

    fn trees(&self, cx: &mut Context<Self>) -> AnyElement {
        let (muted, danger) = (cx.theme().muted_foreground, cx.theme().danger);
        let note = |text: &'static str, color| message("compare-note", text.into(), color);
        let note = match &self.reading {
            Reading::Comparing { .. } => h_flex()
                .gap_2()
                .child(Spinner::new().small())
                .child(note("Comparing…", muted))
                .into_any_element(),
            Reading::Stopped => note("Stopped", muted).into_any_element(),
            Reading::Failed(why) => {
                message("compare-failed", why.clone(), danger).into_any_element()
            }
            Reading::Done(_) if self.rows.is_empty() => {
                note("No differences in tables, columns and indexes", muted).into_any_element()
            }
            Reading::Done(_) => {
                return uniform_list(
                    "compare-rows",
                    self.rows.len(),
                    cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                        let shown = range.filter_map(|ix| Some((ix, this.rows.get(ix)?)));
                        shown.map(|(ix, row)| this.row(ix, row, cx)).collect()
                    }),
                )
                .track_scroll(&self.scroll)
                .size_full()
                .into_any_element();
            }
        };
        div().p_3().child(note).into_any_element()
    }

    fn foot(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        const TABS: [(Foot, &str, &str); 2] = [
            (Foot::Script, "compare-script-tab", "Script"),
            (Foot::Ddl, "compare-ddl-tab", "DDL"),
        ];
        let selected = TABS.iter().position(|(foot, ..)| *foot == self.foot);
        let tabs = TabBar::new("compare-tabs")
            .underline()
            .small()
            .children(TABS.map(|(_, id, name)| {
                Tab::new()
                    .aria_label(name)
                    .child(div().id(id).test_support().child(name))
            }))
            .selected_index(selected.unwrap_or(0))
            .on_click(cx.listener(|this, &ix: &usize, _, cx| {
                if let Some((foot, ..)) = TABS.get(ix) {
                    this.foot = *foot;
                    cx.notify();
                }
            }));
        let border = cx.theme().border;
        let [origin, target] = &self.ddl;
        let text = h_flex()
            .flex_1()
            .min_h_0()
            .items_stretch()
            .text_sm()
            .font_family(cx.theme().mono_font_family.clone());
        let text = match self.foot {
            Foot::Script => text.child(sql(&self.script, "Script")),
            Foot::Ddl => text
                .child(sql(origin, "Origin").border_r_1().border_color(border))
                .child(sql(target, "Target")),
        };
        v_flex()
            .flex_none()
            .h(FOOT_HEIGHT)
            .border_t_1()
            .border_color(border)
            .child(div().flex_none().px_2().child(tabs))
            .child(text)
    }

    fn buttons(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let ready = self.has_script && !self.running;
        h_flex()
            .flex_none()
            .justify_end()
            .gap_2()
            .child(
                Button::new("compare-cancel")
                    .label("Cancel")
                    .on_click(cx.listener(|this, _, _, cx| this.cancel(cx))),
            )
            .child(
                Button::new("compare-execute")
                    .label("Execute")
                    .loading(self.running)
                    .disabled(!ready)
                    .on_click(cx.listener(|this, _, window, cx| this.execute(window, cx))),
            )
            .child(
                Button::new("compare-open")
                    .primary()
                    .label("Open in console")
                    .disabled(!ready)
                    .on_click(cx.listener(|this, _, _, cx| this.open_in_console(cx))),
            )
    }
}

/// Read-only SQL.
fn sql(editor: &Entity<EditorState>, name: &'static str) -> Div {
    div().flex_1().min_w_0().h_full().child(
        Editor::new(editor)
            .readonly(true)
            .bordered(false)
            .aria_label(name)
            .size_full(),
    )
}

impl Render for StructureCompare {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let danger = cx.theme().danger;
        let error = self.error.clone();
        v_flex()
            .id("structure-compare")
            .test_support()
            .track_focus(&self.focus_handle)
            .size_full()
            .text_sm()
            .child(self.tools(cx))
            .child(self.sides(cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .track_focus(&self.tree_focus)
                    .on_key_down(cx.listener(Self::tree_key))
                    .child(self.trees(cx)),
            )
            .child(self.foot(cx))
            .child(
                v_flex()
                    .flex_none()
                    .gap_2()
                    .p_3()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .children(error.map(|error| message("compare-error", error, danger)))
                    .child(self.buttons(cx)),
            )
    }
}
