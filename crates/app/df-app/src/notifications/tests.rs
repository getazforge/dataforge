use gpui_kit::TestAppContext;

use super::{KEPT, Level, Notice, log, notify};

#[gpui_kit::test]
fn the_log_keeps_the_newest_notices_and_counts_the_unread(cx: &mut TestAppContext) {
    cx.update(|cx| {
        for number in 0..=KEPT {
            notify(Notice::new(Level::Success, format!("Notice {number}")), cx);
        }
        let log = log(cx);
        assert_eq!(log.read(cx).notices().len(), KEPT);
        assert_eq!(log.read(cx).notices()[0].title, "Notice 1");
        assert_eq!(log.read(cx).unread(), KEPT);

        log.update(cx, |log, cx| log.mark_read(cx));
        assert_eq!(log.read(cx).unread(), 0);
        assert_eq!(log.read(cx).notices().len(), KEPT);

        log.update(cx, |log, cx| log.clear(cx));
        assert!(log.read(cx).notices().is_empty());
    });
}
