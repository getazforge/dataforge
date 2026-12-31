use std::fs;

use super::super::WindowPlace;
use super::Folder;

const PLACE: WindowPlace = WindowPlace {
    x: -20.,
    y: 40.5,
    width: 900.,
    height: 700.,
};

#[test]
fn each_window_keeps_its_own_place() {
    let folder = Folder::new("windows");
    let store = folder.open();
    assert_eq!(store.load_window("settings").unwrap(), None);

    store.save_window("settings", PLACE).unwrap();
    let other = WindowPlace { x: 7., ..PLACE };
    store.save_window("data_sources", other).unwrap();

    let store = folder.open();
    assert_eq!(store.load_window("settings").unwrap(), Some(PLACE));
    assert_eq!(store.load_window("data_sources").unwrap(), Some(other));
}

#[test]
fn a_damaged_file_is_reported_and_left_as_it_is() {
    let folder = Folder::new("windows-damaged");
    fs::create_dir_all(&folder.0).unwrap();
    let file = folder.0.join("windows.json");
    fs::write(&file, "{").unwrap();

    assert!(folder.open().load_window("settings").is_err());
    assert!(folder.open().save_window("settings", PLACE).is_err());
    assert_eq!(fs::read_to_string(&file).unwrap(), "{");
}
