//! A script as the code style leaves it, beside the settings that change it.

use df_sql::{Dialect, format};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::input::{Editor, EditorState};
use gpui_kit::*;

use super::SettingsPanel;
use crate::highlighter::highlight;
use crate::preferences::{self, Preferences};

const HEIGHT: Pixels = px(260.);

/// Has something for each setting of the page to change.
const SAMPLE: &str = "\
Select c.id, c.name, sum(o.total) as total from customers c \
join orders o on o.customer_id = c.id and o.state = 'paid' \
where c.active = true and c.id in (select customer_id from visits where year > 2020) \
group by c.id, c.name order by total desc limit 10;";

pub(super) struct Preview {
    editor: Entity<EditorState>,
    _follow_settings: Subscription,
}

impl Preview {
    pub fn new(window: &mut Window, cx: &mut Context<SettingsPanel>) -> Self {
        let editor = cx.new(|cx| {
            let mut editor = EditorState::new(window, cx)
                .language("sql")
                .searchable(false)
                .default_value(sample(cx));
            highlight(&mut editor, Some(Dialect::Postgres), cx);
            editor
        });
        let follow_settings = cx.observe_global_in::<Preferences>(window, |this, window, cx| {
            this.preview.editor.update(cx, |editor, cx| {
                let text = sample(cx);
                if editor.value() != text {
                    editor.set_value(text, window, cx);
                }
            });
        });
        Self {
            editor,
            _follow_settings: follow_settings,
        }
    }

    pub fn render(&self, cx: &App) -> impl IntoElement + use<> {
        div()
            .id("code-preview")
            .test_support()
            .h(HEIGHT)
            .border_1()
            .border_color(cx.theme().border)
            .child(
                Editor::new(&self.editor)
                    .readonly(true)
                    .aria_label("Preview")
                    .bordered(false)
                    .size_full(),
            )
    }

    #[cfg(test)]
    pub fn text(&self, cx: &App) -> String {
        self.editor.read(cx).value().to_string()
    }
}

fn sample(cx: &App) -> String {
    let style = preferences::get(cx).code_style();
    format::reformat(Dialect::Postgres, SAMPLE, &style)
}
