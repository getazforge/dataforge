//! What an object is at a glance, from its catalog: a card over its row in the tree, and
//! a dialog for the keyboard. What was read is kept until its schema is listed again.

use std::rc::Rc;
use std::time::Duration;

use df_core::ObjectKind;
use df_driver_api::RoutineEntry;
use gpui_kit::component::hover_card::HoverCard;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme, Icon, Sizable, WindowExt, h_flex, v_flex};
use gpui_kit::*;

use super::model::Node;
use super::row::object_icon;
use super::{ExplorerPanel, roots::Root};
use crate::backend::{DocumentRequest, Documentation};
use crate::palette::kind_name;
use crate::transfer::row_count;

/// How long the pointer rests on a row before its card. One that has to be read asks the
/// server for something, so passing over the tree must not open it.
const KEPT_DELAY: Duration = Duration::from_millis(100);
const READ_DELAY: Duration = Duration::from_millis(500);

const CARD_WIDTH: Pixels = px(440.);
const CARD_HEIGHT: Pixels = px(280.);
const DIALOG_WIDTH: Pixels = px(720.);
const DIALOG_HEIGHT: Pixels = px(480.);

/// What was read of the objects of a source; `None` until the server answers.
#[derive(Default)]
pub(super) struct Documents(Vec<(Node, Option<Answer>)>);

type Answer = Result<Rc<Documentation>, SharedString>;

impl Documents {
    fn get(&self, node: &Node) -> Option<&Option<Answer>> {
        let (_, answer) = self.0.iter().find(|(kept, _)| kept == node)?;
        Some(answer)
    }

    pub fn forget_schema(&mut self, schema: &str) {
        self.0.retain(|(node, _)| node.schema != schema);
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }
}

fn is_documented(kind: &ObjectKind) -> bool {
    *kind != ObjectKind::Schema
}

impl ExplorerPanel {
    fn document(&self, node: &Node) -> Option<&Option<Answer>> {
        self.root(node.source)?.documents.get(node)
    }

    /// Reads the object's documentation unless it is kept. What failed is read again.
    fn read_document(&mut self, node: &Node, cx: &mut Context<Self>) {
        if !matches!(self.document(node), None | Some(Some(Err(_)))) {
            return;
        }
        let routine = node.routine.clone().or_else(|| self.listed_routine(node));
        let Some(root) = self.root_mut(node.source) else {
            return;
        };
        root.documents.0.retain(|(kept, _)| kept != node);
        root.documents.0.push((node.clone(), None));
        let answer = root.backend.document(DocumentRequest {
            schema: node.schema.clone(),
            kind: node.kind.clone(),
            name: node.name.clone(),
            routine,
        });
        let (generation, node) = (root.generation, node.clone());
        cx.spawn(async move |this, cx| {
            let answer = answer.await.map(Rc::new).map_err(SharedString::from);
            this.update(cx, |this, cx| {
                let root = this.asked(node.source, generation);
                let kept = root.and_then(|root| {
                    let mut kept = root.documents.0.iter_mut();
                    kept.find(|(kept, answer)| *kept == node && answer.is_none())
                });
                // Its schema may have been listed again meanwhile.
                if let Some((_, kept)) = kept {
                    *kept = Some(answer);
                    cx.notify();
                }
            })
        })
        .detach();
    }

    /// The entry of a routine known by its name alone, as a bookmark and a name in a
    /// console are: the first of its overloads.
    fn listed_routine(&self, node: &Node) -> Option<RoutineEntry> {
        if node.kind != ObjectKind::Routine {
            return None;
        }
        let mut listed = self.listed(node.source);
        let (_, objects) = listed.find(|(schema, _)| *schema == node.schema)?;
        let mut routines = objects.routines.iter();
        routines.find(|routine| routine.name == node.name).cloned()
    }

    /// Opens the object's documentation over the window.
    pub(super) fn open_document(
        &mut self,
        node: &Node,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.touch(node.source, cx);
        self.read_document(node, cx);
        let (panel, shown) = (cx.entity(), node.clone());
        let view = cx.new(|cx| DocumentView {
            _answers: cx.observe(&panel, |_, _, cx| cx.notify()),
            panel,
            node: shown,
        });
        window.open_dialog(cx, move |dialog, _, _| {
            dialog.w(DIALOG_WIDTH).child(view.clone())
        });
    }
}

struct DocumentView {
    panel: Entity<ExplorerPanel>,
    node: Node,
    _answers: Subscription,
}

impl Render for DocumentView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        content(&self.panel, &self.node, DIALOG_HEIGHT, cx)
    }
}

/// `name`, which shows the card of `node` under the pointer.
pub(super) fn card(
    name: impl IntoElement + 'static,
    id: &SharedString,
    node: Option<&Node>,
    panel: &Entity<ExplorerPanel>,
    cx: &App,
) -> AnyElement {
    let Some(node) = node.filter(|node| is_documented(&node.kind)).cloned() else {
        return name.into_any_element();
    };
    let kept = matches!(panel.read(cx).document(&node), Some(Some(Ok(_))));
    let (read, shown, reads) = (panel.downgrade(), panel.clone(), node.clone());
    HoverCard::new(SharedString::from(format!("card-{id}")))
        .anchor(Anchor::TopLeft)
        .open_delay(if kept { KEPT_DELAY } else { READ_DELAY })
        .trigger_style(StyleRefinement::default().min_w_0())
        .trigger(name)
        .on_open_change(move |open, _, cx| {
            if *open {
                // The explorer is gone only while the window closes.
                let _ = read.update(cx, |this, cx| this.read_document(&reads, cx));
            }
        })
        .content(move |_, _, cx| {
            div()
                .w(CARD_WIDTH)
                .child(content(&shown, &node, CARD_HEIGHT, cx))
        })
        .into_any_element()
}

/// What the object is called, where it is and about how many rows it has, over the script
/// that creates it.
fn content(
    panel: &Entity<ExplorerPanel>,
    node: &Node,
    height: Pixels,
    cx: &App,
) -> impl IntoElement + use<> {
    let explorer = panel.read(cx);
    let source = explorer
        .root(node.source)
        .map(|root: &Root| root.backend.source_name());
    let answer = explorer.document(node).cloned().flatten();
    let theme = cx.theme();
    let (icon, color) = object_icon(&node.kind, cx);
    let rows = answer.as_ref().and_then(|answer| {
        let rows = answer.as_ref().ok()?.rows?;
        // No planner expects a fraction of a row, nor fewer than none.
        Some(format!("≈ {}", row_count(rows.round() as u64)))
    });
    let facts: Vec<_> = [Some(kind_name(&node.kind).to_owned()), source, rows]
        .into_iter()
        .flatten()
        .collect();
    let facts = SharedString::from(facts.join(" · "));
    let name = SharedString::from(format!("{}.{}", node.schema, node.name));
    let body = match answer {
        None => Spinner::new().small().into_any_element(),
        Some(Err(error)) => div()
            .text_sm()
            .text_color(theme.danger)
            .child(error)
            .into_any_element(),
        Some(Ok(document)) => {
            let definition = SharedString::from(document.definition.trim_end().to_owned());
            div()
                .id("document-definition")
                .test_support()
                .role(Role::Label)
                .aria_label(definition.clone())
                .text_sm()
                .font_family(theme.mono_font_family.clone())
                .child(definition)
                .into_any_element()
        }
    };
    v_flex()
        .gap_2()
        .child(
            h_flex()
                .gap_1p5()
                .child(Icon::new(icon).small().text_color(color))
                .child(div().font_weight(FontWeight::SEMIBOLD).child(name)),
        )
        .child(
            div()
                .id("document-facts")
                .test_support()
                .role(Role::Label)
                .aria_label(facts.clone())
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(facts),
        )
        .child(div().max_h(height).overflow_y_scrollbar().child(body))
}
