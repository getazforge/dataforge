use gpui_kit::{TestAppContext, VisualTestContext};

use super::{click, fill, label, on_disk, open, save, shows, type_text};
use crate::data_sources::choices::Section;
use crate::data_sources::form::Field;
use crate::workspace::tests::Folder;

/// Adds the property at `position` of the menu of those not given.
fn add_property(position: usize, cx: &mut VisualTestContext) {
    click("property-add", cx);
    cx.simulate_keystrokes(&vec!["down"; position].join(" "));
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
}

fn property(name: &str, value: &str) -> (String, String) {
    (name.to_owned(), value.to_owned())
}

#[gpui_kit::test]
fn a_known_property_says_what_it_is_and_is_saved(cx: &mut TestAppContext) {
    let folder = Folder::new("properties-known");
    save(&folder, &["a"]);
    let (_, cx) = open(&folder, cx);
    let saved = || on_disk(&folder).remove(0).properties;
    click(Section::Properties.id(), cx);

    add_property(1, cx);
    let about = label(("property-about", 0_usize), cx);
    assert_eq!(about.as_deref(), Some("Seconds to wait for the connection"));
    // The caret waits in the value.
    type_text("5", cx);
    assert!(!shows(("property-error", 0_usize), cx));
    // The one given is not offered again.
    add_property(1, cx);
    type_text("30", cx);
    click("source-apply", cx);
    let (timeout, idle) = (
        property("connect_timeout", "5"),
        property("keepalives_idle", "30"),
    );
    assert_eq!(saved(), [timeout, idle.clone()]);

    click(("property-remove", 0_usize), cx);
    click("source-apply", cx);
    assert_eq!(saved(), [idle]);
}

#[gpui_kit::test]
fn what_the_driver_refuses_is_flagged_and_never_saved(cx: &mut TestAppContext) {
    let folder = Folder::new("properties-refused");
    save(&folder, &["a", "b"]);
    let (_, cx) = open(&folder, cx);
    let saved = || on_disk(&folder).remove(0).properties;
    let error = |cx: &mut VisualTestContext| label(("property-error", 0_usize), cx);
    click(Section::Properties.id(), cx);

    // An empty row is no property yet. PostgreSQL has seven, and then any other.
    add_property(8, cx);
    assert_eq!(error(cx), None);
    for (name, said) in [
        ("sslmode", "SSL mode"),
        ("statment_timeout", "does not know"),
    ] {
        click(("property-name", 0_usize), cx);
        cx.simulate_keystrokes("secondary-a");
        type_text(name, cx);
        let error = error(cx).expect("it is refused");
        assert!(error.contains(said), "{error}");
        assert!(!shows(("property-about", 0_usize), cx));
        click("source-apply", cx);
        assert!(saved().is_empty());
    }

    // Out of sight, the footer names the data source that holds the others back.
    click(("data-source", 1_usize), cx);
    click(Section::General.id(), cx);
    fill(Field::Host, "elsewhere", cx);
    click("source-apply", cx);
    assert_eq!(on_disk(&folder)[1].host, "db");
    let why = label("source-error", cx).expect("it says why");
    assert!(why.starts_with("a: "), "{why}");
}
