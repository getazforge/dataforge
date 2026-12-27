use std::fs::{self, File};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::super::{AfterClose, RecentProject, after_close};
use super::Folder;

fn at(seconds: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(1_700_000_000 + seconds)
}

fn saved_at(folder: &Folder, file: &str, time: SystemTime) {
    File::options()
        .write(true)
        .open(folder.0.join("projects").join(file))
        .unwrap()
        .set_modified(time)
        .unwrap();
}

fn recent(name: &str, saved_at: SystemTime) -> RecentProject {
    RecentProject {
        name: name.to_owned(),
        saved_at,
    }
}

#[test]
fn projects_are_listed_by_their_name_the_last_saved_first() {
    let folder = Folder::new("recent-order");
    let store = folder.open();
    for name in ["shop", "../Año 100%", "billing"] {
        store.save(name, &[]).unwrap();
    }
    saved_at(&folder, "shop.json", at(2));
    saved_at(&folder, "%2e%2e%2f%41%c3%b1o%20100%25.json", at(3));
    saved_at(&folder, "billing.json", at(1));

    assert_eq!(
        store.recent_projects().unwrap(),
        [
            recent("../Año 100%", at(3)),
            recent("shop", at(2)),
            recent("billing", at(1)),
        ]
    );
}

#[test]
fn a_folder_without_projects_lists_none() {
    let folder = Folder::new("recent-none");

    assert_eq!(folder.open().recent_projects().unwrap(), []);
    assert!(!folder.0.exists());

    fs::create_dir_all(folder.0.join("projects")).unwrap();

    assert_eq!(folder.open().recent_projects().unwrap(), []);
}

#[test]
fn a_damaged_project_is_still_listed() {
    let folder = Folder::new("recent-damaged");
    fs::create_dir_all(folder.0.join("projects")).unwrap();
    fs::write(folder.0.join("projects/shop.json"), "{\"tabs\": [").unwrap();
    saved_at(&folder, "shop.json", at(1));

    assert_eq!(
        folder.open().recent_projects().unwrap(),
        [recent("shop", at(1))]
    );
}

#[test]
fn a_file_the_store_would_not_write_is_not_a_project() {
    let folder = Folder::new("recent-stray");
    fs::create_dir_all(folder.0.join("projects")).unwrap();
    let strays = [
        "notes.txt",
        "shop.12-0.tmp",
        "Shop.json",
        "a b.json",
        "100%.json",
        "%zz.json",
        "%2E.json",
        "%61.json",
        "%ff.json",
        "%añ.json",
    ];
    for stray in strays {
        fs::write(folder.0.join("projects").join(stray), "{}").unwrap();
    }

    assert_eq!(folder.open().recent_projects().unwrap(), []);
}

#[test]
fn closing_one_of_several_projects_leaves_the_others() {
    let listed = vec![recent("shop", at(1))];

    assert_eq!(after_close(2, listed), AfterClose::OtherProjects);
}

#[test]
fn closing_the_last_project_shows_the_start_window_with_the_recent_ones() {
    let listed = vec![recent("shop", at(2)), recent("billing", at(1))];

    assert_eq!(
        after_close(1, listed.clone()),
        AfterClose::StartWindow { recent: listed }
    );
}
