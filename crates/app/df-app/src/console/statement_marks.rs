//! What a run's report says on the console's text: each statement that ran has its
//! result in the gutter and its time at the end of its line, until that statement is
//! edited or the next run starts, and a failed one is underlined by [`error_mark`].

use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

use df_core::{StatementResult, query};
use df_driver_api::Engine;
use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::input::{
    EditorState, GutterDecoration, GutterDecorationCollection, InputEdit, InputEditsEvent,
    LineDecoration, LineDecorationCollection, LineDecorationProvider, Rope, RopeExt,
};
use gpui_kit::*;

use super::{ConsolePanel, error_mark};
use crate::backend::RunReport;
use crate::output::log;
use crate::preferences;

struct StatementMark {
    /// The statement's bytes in the editor's text.
    span: Range<usize>,
    failed: bool,
    elapsed: Duration,
    /// It was one statement of the text, not a part a selection cut out of one.
    whole: bool,
}

impl StatementMark {
    fn new(result: &StatementResult, offset: usize) -> Self {
        Self {
            span: offset + result.span.start..offset + result.span.end,
            failed: result.outcome.is_err(),
            elapsed: result.elapsed,
            whole: false,
        }
    }

    /// Moves with `edit`, unless it changed the statement.
    fn follow(&mut self, edit: &InputEdit) -> bool {
        if edit.start_byte >= self.span.end {
            return true;
        }
        let before = edit.old_end_byte <= self.span.start;
        if before {
            let moved = |at: usize| at - edit.old_end_byte + edit.new_end_byte;
            self.span = moved(self.span.start)..moved(self.span.end);
        }
        before
    }
}

/// The marks of the last run.
pub(super) struct StatementMarks {
    marks: Vec<StatementMark>,
    /// One for each view of the text.
    gutters: Vec<Gutters>,
}

struct Gutters {
    view: Entity<EditorState>,
    icons: LineDecorationCollection,
    /// In place of the icons, which the editor only draws beside line numbers.
    bars: Option<GutterDecorationCollection>,
}

impl StatementMarks {
    pub(super) fn new(editor: &Entity<EditorState>, cx: &mut App) -> Self {
        let mut marks = Self {
            marks: Vec::new(),
            gutters: Vec::new(),
        };
        marks.add_view(editor, cx);
        marks
    }

    pub(super) fn add_view(&mut self, view: &Entity<EditorState>, cx: &mut App) {
        let icons = view.update(cx, |view, cx| {
            view.create_line_decorations_collection(Rc::new(Gutter(Vec::new())), cx)
        });
        self.gutters.push(Gutters {
            view: view.clone(),
            icons,
            bars: None,
        });
        self.draw(view, cx);
    }

    /// Forgets the view added last.
    pub(super) fn drop_view(&mut self) {
        self.gutters.pop();
    }

    fn set(
        &mut self,
        mut marks: Vec<StatementMark>,
        engine: Engine,
        editor: &Entity<EditorState>,
        cx: &mut App,
    ) {
        let text = editor.read(cx).value();
        let statements = query::split(engine, &text);
        for mark in &mut marks {
            mark.whole = statements.iter().any(|found| found.span == mark.span);
        }
        self.marks = marks;
        self.draw(editor, cx);
    }

    /// The bars of each view that has them.
    #[cfg(test)]
    pub fn bar_ranges(&self, cx: &App) -> Vec<Vec<Range<usize>>> {
        let bars = self.gutters.iter().filter_map(|view| view.bars.as_ref());
        bars.map(|bars| bars.get_ranges(cx)).collect()
    }

    /// Keeps the marks of the statements `edits` left alone.
    pub(super) fn follow(
        &mut self,
        edits: &InputEditsEvent,
        engine: Engine,
        editor: &Entity<EditorState>,
        cx: &mut App,
    ) {
        if self.marks.is_empty() {
            return;
        }
        for (edit, _) in edits.edits() {
            self.marks.retain_mut(|mark| mark.follow(edit));
        }
        // Text typed against a statement changes it without touching its bytes.
        let text = editor.read(cx).value();
        let statements = query::split(engine, &text);
        self.marks
            .retain(|mark| !mark.whole || statements.iter().any(|found| found.span == mark.span));
        self.draw(editor, cx);
    }

    /// Shows the marks of the text of `editor` in every view.
    pub(super) fn draw(&mut self, editor: &Entity<EditorState>, cx: &mut App) {
        let rows = Rc::new(Gutter(self.rows(editor.read(cx).text())));
        let line_numbers = preferences::get(cx).line_numbers;
        let bars = self.bars(cx);
        for gutters in &mut self.gutters {
            gutters.icons.set_provider(rows.clone(), cx);
            if line_numbers {
                if let Some(drawn) = gutters.bars.take() {
                    drawn.dispose(cx);
                }
            } else {
                let drawn = gutters.bars.get_or_insert_with(|| {
                    gutters.view.update(cx, |view, cx| {
                        view.create_gutter_decorations_collection(Vec::new(), cx)
                    })
                });
                drawn.set(bars.clone(), cx);
            }
        }
    }

    /// A bar beside the lines of each marked statement, a failed one over the others.
    fn bars(&self, cx: &App) -> Vec<GutterDecoration> {
        let theme = cx.theme();
        let mut marks: Vec<_> = self.marks.iter().collect();
        marks.sort_by_key(|mark| mark.failed);
        marks
            .into_iter()
            .map(|mark| {
                let color = if mark.failed {
                    theme.danger
                } else {
                    theme.success
                };
                GutterDecoration::new(mark.span.clone()).with_color(color)
            })
            .collect()
    }

    /// Each row where a marked statement starts, and whether one of those failed: the
    /// gutter has room for one icon.
    pub(super) fn rows(&self, text: &Rope) -> Vec<(usize, bool)> {
        let mut rows: Vec<(usize, bool)> = Vec::new();
        for mark in &self.marks {
            let row = text.offset_to_point(mark.span.start).row;
            match rows.last_mut() {
                Some((last, failed)) if *last == row => *failed |= mark.failed,
                _ => rows.push((row, mark.failed)),
            }
        }
        rows
    }

    /// The byte where each marked line ends, and the times of the statements that end
    /// on it.
    pub(super) fn times(&self, text: &Rope) -> Vec<(usize, String)> {
        let mut times: Vec<(usize, String)> = Vec::new();
        for mark in &self.marks {
            let end = text.line_end_offset(text.offset_to_point(mark.span.end).row);
            let time = log::duration(mark.elapsed);
            match times.last_mut() {
                Some((last, joined)) if *last == end => {
                    joined.push_str(" · ");
                    joined.push_str(&time);
                }
                _ => times.push((end, time)),
            }
        }
        times
    }
}

/// The result icons, by the row where each statement starts.
struct Gutter(Vec<(usize, bool)>);

impl LineDecorationProvider for Gutter {
    fn line_decorations(&self, _: Range<usize>, cx: &App) -> Vec<LineDecoration> {
        let theme = cx.theme();
        let decoration = |&(row, failed): &(usize, bool)| {
            let (icon, color) = if failed {
                (IconName::CircleX, theme.danger)
            } else {
                (IconName::CircleCheck, theme.success)
            };
            LineDecoration::new(row).with_gutter_icon(icon.path(), color)
        };
        self.0.iter().map(decoration).collect()
    }

    /// Always, so the text does not move when the marks come and go.
    fn has_gutter_icons(&self) -> bool {
        true
    }
}

/// Paints the times over the editor of `view`, which has no text of its own after a line.
/// It goes after the editor, to read the layout of this frame.
pub(super) fn time_labels(
    console: Entity<ConsolePanel>,
    view: Entity<EditorState>,
) -> impl IntoElement {
    let paint = move |_: Bounds<Pixels>, _: (), window: &mut Window, cx: &mut App| {
        let console = console.read(cx);
        let editor = view.read(cx);
        let line_height = window.line_height();
        let mut area = editor.input_bounds();
        // Scrolled sideways, a time must not cover the gutter.
        let gutter = editor.line_number_width();
        area.origin.x += gutter;
        area.size.width -= gutter;
        let labels: Vec<_> = console
            .statement_marks
            .times(editor.text())
            .into_iter()
            .filter_map(|(end, time)| Some((editor.range_to_bounds(&(end..end))?, time)))
            .collect();
        let font_size = rems(0.75).to_pixels(window.rem_size());
        let color = cx.theme().muted_foreground;
        let font = window.text_style().font();
        window.with_content_mask(Some(ContentMask { bounds: area }), |window| {
            for (at, time) in labels {
                let run = TextRun {
                    len: time.len(),
                    font: font.clone(),
                    color,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let line = window
                    .text_system()
                    .shape_line(time.into(), font_size, &[run], None);
                let origin = at.origin + point(line_height, px(0.));
                // A time that cannot be drawn is only missing.
                let _ = line.paint(origin, at.size.height, TextAlign::Left, None, window, cx);
            }
        });
    };
    canvas(|_, _, _| (), paint).absolute().size_full()
}

impl ConsolePanel {
    /// Underlines `mark`, a byte range and its hover text, in every view.
    fn mark_error(&self, mark: Option<(Range<usize>, String)>, cx: &mut App) {
        for view in self.views() {
            view.update(cx, |view, cx| error_mark::show(view, mark.clone(), cx));
        }
    }

    /// `answer`, once the console has marked what it says of `sql`. `sql` is what is
    /// being run, from byte `offset` of the editor's text.
    pub(super) fn marking(
        &mut self,
        sql: &str,
        offset: usize,
        answer: impl Future<Output = Result<RunReport, String>> + 'static,
        cx: &mut Context<Self>,
    ) -> impl Future<Output = Result<RunReport, String>> + 'static {
        self.runs += 1;
        let run = self.runs;
        self.mark_error(None, cx);
        let engine = self.engine();
        self.statement_marks
            .set(Vec::new(), engine, &self.editor, cx);
        let text = self.editor.read(cx).value();
        // Several selections are sent joined, which is nowhere in the text.
        let in_text = text.get(offset..).is_some_and(|rest| rest.starts_with(sql));
        let this = cx.weak_entity();
        let mut cx = cx.to_async();
        async move {
            let answer = answer.await;
            if let (Ok(report), true) = (&answer, in_text) {
                let statements = &report.run.statements;
                let marks = statements
                    .iter()
                    .map(|result| StatementMark::new(result, offset))
                    .collect();
                let failed = statements.iter().find_map(error_mark::failure);
                // A closed console has nothing left to mark.
                let _ = this.update(&mut cx, |this, cx| {
                    // The spans are of no use in a text edited since, and a newer run
                    // has its own.
                    if this.runs == run && this.editor.read(cx).value() == text {
                        if let Some((range, message)) = failed {
                            let range = offset + range.start..offset + range.end;
                            this.mark_error(Some((range, message)), cx);
                        }
                        this.statement_marks.set(marks, engine, &this.editor, cx);
                        cx.notify();
                    }
                });
            }
            answer
        }
    }
}
