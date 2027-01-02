//! The open table's exact row count, asked for on demand and stoppable.

use gpui_kit::component::table::TableState;
use gpui_kit::*;

use super::delegate::{Count, GridDelegate, Status};
use super::navigate::{Going, go_on};
use crate::tasks;

impl GridDelegate {
    /// Counts the rows that match the filter, unless a count or a filter is running.
    pub fn count_rows(&mut self, cx: &mut Context<TableState<Self>>) {
        if self.applying || self.count == Count::Running {
            return;
        }
        self.count = Count::Running;
        self.status = Status::Busy("counting".into());
        cx.notify();
        let backend = self.backend.clone();
        let answer = tasks::track(
            "Count rows",
            move |_| backend.stop_count(),
            self.backend.count_rows(),
            cx,
        );
        let generation = self.generation;
        cx.spawn(async move |state, cx| {
            let total = answer.await;
            state.update(cx, |state, cx| {
                state.delegate_mut().counted(generation, total);
                go_on(state, cx);
                cx.notify();
            })
        })
        .detach();
    }

    pub fn stop_count(&self) {
        if self.count == Count::Running {
            self.backend.stop_count();
        }
    }

    fn counted(&mut self, generation: u64, total: Result<u64, String>) {
        // A new filter or another table has forgotten this count.
        if generation != self.generation || self.count != Count::Running {
            return;
        }
        match total {
            Ok(total) => {
                self.count = Count::Total(total);
                self.status = Status::Idle(String::new());
            }
            Err(err) => {
                self.count = Count::Unknown;
                // Only the move to the end waits for the count.
                self.going = self.going.take().filter(|to| !matches!(to, Going::End));
                self.status = Status::Error(err);
            }
        }
    }
}
