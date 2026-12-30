use super::Folder;
use crate::workspace::{ExportChoice, FieldChoice};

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
