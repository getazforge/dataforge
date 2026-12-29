//! The window without a project: the saved ones, to open one again. It saves nothing,
//! and closing it quits the app.

#[cfg(test)]
mod tests;

use std::time::SystemTime;

use df_core::workspace::{AfterClose, RecentProject, WorkspaceStore, after_close};
use gpui_kit::component::button::Button;
use gpui_kit::component::{ActiveTheme, Root, TitleBar, v_flex};
use gpui_kit::*;
use jiff::Timestamp;
use jiff::tz::TimeZone;

use crate::icons::project_badge;
use crate::list_row::{list_heading, list_row};
use crate::saved_tabs;
use crate::title_bar::system_draws_title;
use crate::workspace::{Setup, Workspace};

const WIDTH: Pixels = px(480.);

pub struct StartWindow {
    setup: Setup,
    recent: Vec<RecentProject>,
    /// Why the projects cannot be listed, or the one chosen cannot be opened.
    error: Option<SharedString>,
}

/// Puts on screen what follows closing the window's project, which `store` holds.
pub fn follow_close(setup: Setup, store: &WorkspaceStore, window: &mut Window, cx: &mut App) {
    let (recent, error) = match store.recent_projects() {
        Ok(recent) => (recent, None),
        Err(error) => (Vec::new(), Some(error.to_string().into())),
    };
    // The app has one project window, so no other project is left open.
    let AfterClose::StartWindow { recent } = after_close(1, recent) else {
        return;
    };
    // In place of the handler that saved the project.
    window.on_window_should_close(cx, |_, cx| {
        cx.quit();
        true
    });
    window.set_window_title("DataForge");
    window.replace_root(cx, |window, cx| {
        let view = cx.new(|_| StartWindow {
            setup,
            recent,
            error,
        });
        Root::new(view, window, cx)
    });
}

impl StartWindow {
    /// Opens `project` in this window, or says why it cannot be.
    fn open(&mut self, project: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(config_dir) = self.setup.config_dir.as_deref() else {
            return;
        };
        if let Err(error) = saved_tabs::check(&WorkspaceStore::new(config_dir), &project) {
            self.error = Some(error.into());
            cx.notify();
            return;
        }
        let mut setup = self.setup.clone();
        // The settings may have changed while the last project was open.
        setup.settings = crate::load_settings(setup.config_dir.as_deref());
        window.replace_root(cx, |window, cx| {
            let view = cx.new(|cx| Workspace::new(setup, project, window, cx));
            Root::new(view, window, cx)
        });
    }

    fn row(&self, position: usize, project: &RecentProject, cx: &mut Context<Self>) -> Button {
        let name = project.name.clone();
        let badge = project_badge(&name, cx);
        let saved_at = Some(local_time(project.saved_at).into());
        list_row(("project", position), badge, name.clone(), saved_at, cx)
            .on_click(cx.listener(move |this, _, window, cx| this.open(name.clone(), window, cx)))
    }
}

/// The date and time in the system's time zone; empty for a time past any calendar.
fn local_time(time: SystemTime) -> String {
    Timestamp::try_from(time).map_or_else(
        |_| String::new(),
        |time| {
            time.to_zoned_datetime(TimeZone::system())
                .strftime("%Y-%m-%d %H:%M")
                .to_string()
        },
    )
}

impl Render for StartWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows: Vec<_> = self
            .recent
            .iter()
            .enumerate()
            .map(|(position, project)| self.row(position, project, cx))
            .collect();
        let error = self.error.clone().map(|error| {
            div()
                .id("start-error")
                .test_support()
                .role(Role::Label)
                .aria_label(error.clone())
                .px_2()
                .pt_2()
                .text_sm()
                .text_color(cx.theme().danger)
                .child(error)
        });
        let content = v_flex()
            .id("start-window")
            .test_support()
            .flex_1()
            .min_h_0()
            .w_full()
            .items_center()
            .p_8()
            .overflow_y_scroll()
            .child(
                v_flex()
                    .w(WIDTH)
                    .children((!rows.is_empty()).then(|| list_heading("Recent projects", cx)))
                    .children(rows)
                    .children(error),
            );
        v_flex()
            .size_full()
            .children((!system_draws_title(window)).then(|| {
                TitleBar::new()
                    .pl_2()
                    .bg(cx.theme().title_bar)
                    .on_close_window(|_, _, cx| cx.quit())
                    .child(div().text_sm().child("DataForge"))
            }))
            .child(content)
    }
}
