//! The popup: the statements run on one data source, newest first, a search over
//! them and the whole text of the highlighted one, in a dialog over the window.

use df_core::workspace::{HistoryEntry, HistoryOutcome, QueryHistory};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::command::{Command, CommandGroup, CommandItem, CommandState};
use gpui_kit::component::input::{EditorState, Escape};
use gpui_kit::component::{ActiveTheme, Disableable, Sizable, WindowExt, h_flex, v_flex};
use gpui_kit::*;

use crate::dialog::open_dialog;
use crate::layouts::prompt::{PromptView, Submitted};
use crate::output::log::{self, Outcome};
use crate::palette::restart_highlight;
use crate::popup;

const LIST_HEIGHT: Pixels = px(320.);
const PREVIEW_HEIGHT: Pixels = px(160.);

enum PopupEvent {
    Paste(String),
    Clear,
    Dismiss,
}

pub struct HistoryPopup {
    history: Entity<QueryHistory>,
    data_source: String,
    state: Entity<CommandState>,
    query: SharedString,
    /// What the list shows, newest first.
    found: Vec<HistoryEntry>,
    /// Queries searched so far.
    searches: usize,
    _observe: [Subscription; 2],
}

impl HistoryPopup {
    fn new(
        history: Entity<QueryHistory>,
        data_source: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let state = cx.new(|cx| CommandState::new(window, cx));
        let observe = [
            // A run that ends while the popup is open shows up in it.
            cx.observe(&history, |this, _, cx| this.refresh(cx)),
            // The preview follows the highlight.
            cx.observe(&state, |_, _, cx| cx.notify()),
        ];
        let mut this = Self {
            history,
            data_source,
            state,
            query: SharedString::default(),
            found: Vec::new(),
            searches: 0,
            _observe: observe,
        };
        this.refresh(cx);
        this
    }

    fn search(&mut self, query: &str, cx: &mut Context<Self>) {
        self.query = query.to_owned().into();
        self.searches += 1;
        self.refresh(cx);
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        let history = self.history.read(cx);
        self.found = history
            .search(&self.query)
            .into_iter()
            .rev()
            .filter(|entry| entry.data_source == self.data_source)
            .cloned()
            .collect();
        cx.notify();
    }

    /// The highlighted entry; the list highlights its first until moved.
    fn selected(&self, cx: &App) -> Option<&HistoryEntry> {
        let index = self.state.read(cx).selected_index();
        self.found.get(index.map_or(0, |index| index.row))
    }

    fn paste(&mut self, row: usize, cx: &mut Context<Self>) {
        if let Some(entry) = self.found.get(row) {
            cx.emit(PopupEvent::Paste(entry.sql.clone()));
        }
    }

    /// Escape closes at once, where the list alone would first clear the query.
    fn dismiss(&mut self, _: &Escape, _: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        cx.emit(PopupEvent::Dismiss);
    }

    #[cfg(test)]
    pub fn listed(&self) -> Vec<String> {
        self.found
            .iter()
            .map(|entry| columns(entry).join(" | "))
            .collect()
    }

    #[cfg(test)]
    pub fn previewed(&self, cx: &App) -> Option<String> {
        self.selected(cx).map(|entry| entry.sql.clone())
    }

    fn list(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (on_query, on_confirm) = (cx.entity().downgrade(), cx.entity().downgrade());
        let command = Command::new(&self.state)
            .filterable(false)
            .bordered(false)
            .max_h(LIST_HEIGHT)
            .placeholder("Search")
            .empty(|_, _, cx| {
                div()
                    .p_2()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child("No queries yet")
            })
            .on_query(move |query, _, cx| {
                // The popup is gone only once its dialog closed.
                let _ = on_query.update(cx, |this, cx| this.search(query, cx));
            })
            .on_confirm(move |index, _, cx| {
                let _ = on_confirm.update(cx, |this, cx| this.paste(index.row, cx));
            });
        restart_highlight(command, self.searches)
            .group(CommandGroup::new().items(self.found.iter().map(item)))
    }

    fn preview(&self, cx: &App) -> Option<impl IntoElement + use<>> {
        let sql = self.selected(cx)?.sql.clone();
        let preview = div()
            .id("history-preview")
            .h(PREVIEW_HEIGHT)
            .overflow_y_scroll()
            .p_2()
            .border_t_1()
            .border_color(cx.theme().border)
            .text_sm()
            .font_family(cx.theme().mono_font_family.clone())
            .child(sql);
        Some(preview)
    }
}

impl EventEmitter<PopupEvent> for HistoryPopup {}

impl Focusable for HistoryPopup {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.state.focus_handle(cx)
    }
}

impl Render for HistoryPopup {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let paste = Button::new("history-paste")
            .primary()
            .small()
            .label("Paste")
            .disabled(self.found.is_empty())
            .on_click(cx.listener(|this, _, _, cx| {
                if let Some(entry) = this.selected(cx) {
                    let sql = entry.sql.clone();
                    cx.emit(PopupEvent::Paste(sql));
                }
            }));
        let clear = Button::new("history-clear")
            .small()
            .label("Clear")
            .disabled(self.found.is_empty())
            .on_click(cx.listener(|_, _, _, cx| cx.emit(PopupEvent::Clear)));
        v_flex()
            .rounded(cx.theme().radius_lg)
            .bg(cx.theme().popover)
            .capture_action(cx.listener(Self::dismiss))
            .child(self.list(cx))
            .children(self.preview(cx))
            .child(h_flex().justify_between().p_2().child(clear).child(paste))
    }
}

/// The statement's first line, when it ran, and its rows or that it failed.
fn columns(entry: &HistoryEntry) -> [String; 3] {
    let outcome = match entry.outcome {
        HistoryOutcome::Succeeded { rows, has_more } => log::row_count(&Outcome::Rows {
            count: usize::try_from(rows).unwrap_or(usize::MAX),
            more: has_more,
        }),
        HistoryOutcome::Failed => None,
    };
    [
        log::first_line(&entry.sql),
        log::clock(entry.started_at),
        outcome.unwrap_or_else(|| "failed".to_owned()),
    ]
}

fn item(entry: &HistoryEntry) -> CommandItem {
    let [statement, time, outcome] = columns(entry).map(SharedString::from);
    let failed = entry.outcome == HistoryOutcome::Failed;
    CommandItem::new()
        .label(statement.clone())
        .child(move |_, cx| {
            let theme = cx.theme();
            let (icon, color) = if failed {
                (IconName::CircleX, theme.danger)
            } else {
                (IconName::CircleCheck, theme.success)
            };
            let detail = || {
                div()
                    .flex_none()
                    .text_xs()
                    .text_color(theme.muted_foreground)
            };
            popup::list_row(Some(popup::list_icon(icon).text_color(color)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_family(theme.mono_font_family.clone())
                        .child(statement.clone()),
                )
                .child(detail().child(outcome.clone()))
                .child(detail().child(time.clone()))
        })
}

/// The popup while its dialog is up.
pub struct HistoryDialog {
    #[cfg(test)]
    pub popup: Entity<HistoryPopup>,
    _events: Subscription,
}

/// Clears the history of `data_source` once the user agrees to lose it.
fn confirm_clear<T: 'static>(
    history: &Entity<QueryHistory>,
    data_source: String,
    window: &mut Window,
    cx: &mut Context<T>,
) {
    let question = format!("The query history of {data_source} will be removed.");
    let view = cx.new(|_| PromptView::confirm(question, "Clear"));
    let dialog = open_dialog("Clear query history".into(), &view, window, cx);
    let history = history.clone();
    cx.subscribe_in(&view, window, move |_, _, _: &Submitted, window, cx| {
        window.close_dialog_by_id(dialog, cx);
        history.update(cx, |history, cx| {
            history.clear(&data_source);
            cx.notify();
        });
    })
    // It ends with the dialog's view.
    .detach();
}

/// Opens the popup over the window; Paste inserts at the caret of `editor`.
pub fn open<T: 'static>(
    history: Entity<QueryHistory>,
    data_source: String,
    editor: Entity<EditorState>,
    window: &mut Window,
    cx: &mut Context<T>,
) -> HistoryDialog {
    let popup = cx.new(|cx| HistoryPopup::new(history.clone(), data_source.clone(), window, cx));
    let dialog = popup::open_search(&popup, window, cx);
    let events = cx.subscribe_in(&popup, window, move |_, _, event, window, cx| {
        // Closing first gives the focus back to the console.
        window.close_dialog_by_id(dialog, cx);
        match event {
            PopupEvent::Paste(sql) => {
                editor.update(cx, |editor, cx| editor.insert(sql.clone(), window, cx));
            }
            PopupEvent::Clear => confirm_clear(&history, data_source.clone(), window, cx),
            PopupEvent::Dismiss => {}
        }
    });
    HistoryDialog {
        #[cfg(test)]
        popup,
        _events: events,
    }
}
