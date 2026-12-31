use super::Folder;
use crate::workspace::{ExportChoice, FieldChoice, SavedDock};

#[test]
fn the_last_export_is_kept_for_its_project() {
    let folder = Folder::new("export");
    let csv = ExportChoice {
        format: "CSV".into(),
        fields: Some(FieldChoice {
            header: false,
            null_text: "NULL".into(),
        }),
    };
    let json = ExportChoice {
        format: "JSON".into(),
        fields: None,
    };
    assert_eq!(folder.open().load_export("shop").unwrap(), None);
    for choice in [csv, json] {
        folder.open().save_export("shop", &choice).unwrap();
        assert_eq!(folder.open().load_export("shop").unwrap(), Some(choice));
    }
    assert_eq!(folder.open().load_export("other").unwrap(), None);
}

#[test]
fn how_the_value_panel_was_left_is_kept_for_its_project() {
    let folder = Folder::new("value-panel");
    assert_eq!(folder.open().load_value_panel("shop").unwrap(), None);
    for (size, open, kept) in [(420., true, 420.), (9_000., false, 4_000.)] {
        let panel = SavedDock { size, open };
        folder.open().save_value_panel("shop", panel).unwrap();
        let loaded = folder.open().load_value_panel("shop").unwrap();
        assert_eq!(loaded, Some(SavedDock { size: kept, open }));
    }
    assert_eq!(folder.open().load_value_panel("other").unwrap(), None);
}
