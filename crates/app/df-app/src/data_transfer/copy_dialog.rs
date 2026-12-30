//! The content of the "Copy table" dialog: the target, what happens to it, and which
//! column goes where. It runs nothing.

use df_core::transfer::{ColumnMap, CopyMode, CopyPlan};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme, Selectable, Sizable, h_flex, v_flex};
use gpui_kit::*;

use super::picker::TablePicker;
use super::{TableAt, dialog_buttons};
use crate::backend::Sources;
use crate::dialog::{DialogBody, message};
use crate::production::TypedName;

type Run = Box<dyn Fn(&TableAt, TableAt, CopyPlan, &mut Window, &mut App)>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mode {
    Create,
    Append,
    Replace,
}

struct Mapped {
    from: String,
    to: Entity<InputState>,
    copied: bool,
}

pub(super) struct CopyView {
    from: TableAt,
    pub(super) target: Entity<TablePicker>,
    mode: Mode,
    columns: Vec<Mapped>,
    /// The target's name, typed again before its rows are replaced.
    pub(super) typed: TypedName,
    error: Option<SharedString>,
    run: Run,
    _loading: Task<()>,
    _changes: Vec<Subscription>,
}

impl CopyView {
    pub fn new(
        from: TableAt,
        sources: Entity<Sources>,
        run: Run,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let target = cx.new(|cx| TablePicker::new(sources, &from, window, cx));
        let retargeted = cx.observe_in(&target, window, |this, _, window, cx| {
            let name = this.target_name(cx);
            this.typed.expect(name, window, cx);
            cx.notify();
        });
        let typed = TypedName::new(SharedString::default(), window, cx);
        let TableAt { source, table } = &from;
        let details = source.table_details(&table.schema, &table.table);
        let loading = cx.spawn_in(window, async move |this, cx| {
            let details = details.await;
            // The view goes with its dialog.
            let _ = this.update_in(cx, |this, window, cx| {
                match details {
                    Ok(details) => {
                        for column in details.columns {
                            this.add_column(column.name, window, cx);
                        }
                    }
                    Err(error) => this.error = Some(error.into()),
                }
                cx.notify();
            });
        });
        let mut view = Self {
            from,
            target,
            mode: Mode::Create,
            columns: Vec::new(),
            typed,
            error: None,
            run,
            _loading: loading,
            _changes: vec![retargeted],
        };
        let name = view.target_name(cx);
        view.typed.expect(name, window, cx);
        view
    }

    fn add_column(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        let value = name.clone();
        let to = cx.new(|cx| InputState::new(window, cx).default_value(value));
        self._changes
            .push(cx.subscribe(&to, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }));
        self.columns.push(Mapped {
            from: name,
            to,
            copied: true,
        });
    }

    /// `schema.table` of the target; empty while it is incomplete.
    fn target_name(&self, cx: &App) -> SharedString {
        let chosen = self.target.read(cx).chosen(cx);
        chosen.map_or_else(Default::default, |to| {
            format!("{}.{}", to.table.schema, to.table.table).into()
        })
    }

    pub fn set_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        self.mode = mode;
        cx.notify();
    }

    /// The target and what to do, once nothing is missing.
    pub fn plan(&self, cx: &App) -> Option<(TableAt, CopyPlan)> {
        let to = self.target.read(cx).chosen(cx)?;
        let columns = self
            .columns
            .iter()
            .filter(|column| column.copied)
            .map(|column| {
                let name = column.to.read(cx).value().trim().to_owned();
                (!name.is_empty()).then(|| ColumnMap {
                    from: column.from.clone(),
                    to: name,
                })
            })
            .collect::<Option<Vec<_>>>()?;
        let mode = match self.mode {
            Mode::Create => CopyMode::Create,
            Mode::Append => CopyMode::Append,
            Mode::Replace => {
                // Against the target as it is now, whatever the field last asked for.
                let confirmed = self.typed.typed(cx);
                if confirmed != self.target_name(cx).as_ref() {
                    return None;
                }
                CopyMode::Replace { confirmed }
            }
        };
        let same_database = to.source.key() == self.from.source.key();
        let itself = same_database && to.table == self.from.table;
        if columns.is_empty() || itself {
            return None;
        }
        let plan = CopyPlan {
            source: self.from.table.clone(),
            target: to.table.clone(),
            same_database,
            columns,
            mode,
        };
        Some((to, plan))
    }

    fn mode_button(
        &self,
        (id, label, mode): (&'static str, &'static str, Mode),
        cx: &mut Context<Self>,
    ) -> Button {
        Button::new(id)
            .label(label)
            .small()
            .ghost()
            .selected(self.mode == mode)
            .on_click(cx.listener(move |this, _, _, cx| this.set_mode(mode, cx)))
    }

    fn mapping(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let rows = self.columns.iter().enumerate().map(|(ix, column)| {
            let checkbox = Checkbox::new(("copy-column", ix))
                .label(column.from.clone())
                .checked(column.copied)
                .on_click(cx.listener(move |this, &checked, _, cx| {
                    this.columns[ix].copied = checked;
                    cx.notify();
                }));
            h_flex()
                .gap_2()
                .child(div().w_1_2().min_w_0().child(checkbox))
                .child(
                    div().w_1_2().child(
                        Input::new(&column.to)
                            .small()
                            .aria_label(column.from.clone()),
                    ),
                )
        });
        v_flex()
            .id("copy-columns")
            .gap_1()
            .max_h(px(260.))
            .overflow_y_scroll()
            .children(rows.collect::<Vec<_>>())
    }
}

impl DialogBody for CopyView {
    fn first_input(&self) -> Option<&Entity<InputState>> {
        None
    }

    fn width() -> Option<Pixels> {
        Some(px(560.))
    }
}

impl Render for CopyView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ready = self.plan(cx).is_some();
        let replacing = self.mode == Mode::Replace;
        let modes = [
            ("copy-create", "New table", Mode::Create),
            ("copy-append", "Append", Mode::Append),
            ("copy-replace", "Replace rows", Mode::Replace),
        ];
        let modes: Vec<_> = modes.map(|mode| self.mode_button(mode, cx)).into();
        let action = Button::new("copy-run").label("Copy");
        let action = if replacing {
            action.danger()
        } else {
            action.primary()
        };
        let danger = cx.theme().danger;
        v_flex()
            .gap_3()
            .child(self.target.clone())
            .child(h_flex().gap_1().children(modes))
            .child(self.mapping(cx))
            .children(replacing.then(|| {
                let text = format!("Deletes every row of {}", self.target_name(cx));
                message("copy-warning", text.into(), danger)
            }))
            .children(replacing.then(|| self.typed.render()))
            .children(
                self.error
                    .clone()
                    .map(|error| message("copy-error", error, danger)),
            )
            .child(dialog_buttons(
                action,
                ready,
                |this: &mut Self, window, cx| {
                    if let Some((to, plan)) = this.plan(cx) {
                        (this.run)(&this.from, to, plan, window, cx);
                    }
                },
                cx,
            ))
    }
}
