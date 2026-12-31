use std::sync::Arc;

use df_driver_api::{Closer, Column, Engine};
use forge_secrets::MemoryStore;

use super::*;
use crate::ai::limits::{ANSWER_BYTES, CELL_BYTES};
use crate::test_session::{Closed, Scripted};

const LIMIT: Duration = Duration::from_secs(5);

/// A cursor of pages of `max` over `rows` of one value, and whether its session is closed.
fn cursor(rows: Vec<String>, max: usize, unused: Duration) -> (Cursor, Arc<Closed>) {
    wide_cursor(
        rows.into_iter().map(|value| vec![value]).collect(),
        max,
        unused,
    )
}

fn wide_cursor(rows: Vec<Vec<String>>, max: usize, unused: Duration) -> (Cursor, Arc<Closed>) {
    let columns = rows.first().map_or(1, Vec::len);
    let column = Column {
        name: "v".to_owned(),
        type_name: "text".to_owned(),
    };
    let rows = rows
        .into_iter()
        .map(|row| row.into_iter().map(Some).collect())
        .collect();
    let session = Scripted {
        result: Some((vec![column; columns], rows)),
        ..Scripted::default()
    };
    let closed = session.closed.clone();
    let bounds = Bounds::of(&session, LIMIT);
    let read = Read {
        engine: Engine::Postgres,
        sql: "select v".to_owned(),
        max,
    };
    let cursor = Cursor::start("shop", Box::new(session), bounds, read, unused);
    (cursor, closed)
}

fn numbers(count: usize) -> Vec<String> {
    (0..count).map(|n| n.to_string()).collect()
}

fn values(page: ReadAnswer) -> Vec<String> {
    page.rows.into_iter().flatten().flatten().collect()
}

async fn until_closed(closed: &Closed) {
    let wait = async {
        while !closed.is_closed() {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    };
    tokio::time::timeout(LIMIT, wait).await.expect("closes");
}

#[tokio::test]
async fn pages_follow_each_other_and_the_last_closes_the_session() {
    let (cursor, closed) = cursor(numbers(5), 2, UNUSED);
    for (expected, more) in [
        (vec!["0", "1"], true),
        (vec!["2", "3"], true),
        (vec!["4"], false),
    ] {
        let page = cursor.page().await.unwrap();
        assert_eq!(page.more_rows, more);
        assert_eq!(values(page), expected);
    }
    until_closed(&closed).await;
    assert!(matches!(cursor.page().await, Err(AiError::CursorGone(_))));
}

#[tokio::test]
async fn a_full_page_with_nothing_after_it_is_the_last() {
    let (cursor, _) = cursor(numbers(2), 2, UNUSED);
    assert!(!cursor.page().await.unwrap().more_rows);
}

#[tokio::test]
async fn rows_an_answer_has_no_room_for_are_in_the_next() {
    let rows: Vec<String> = (0..60)
        .map(|n| format!("{n:02}{}", "x".repeat(CELL_BYTES)))
        .collect();
    let (cursor, _) = cursor(rows, 100, UNUSED);
    let mut seen = Vec::new();
    loop {
        let page = cursor.page().await.unwrap();
        assert_eq!(page.cut_values, page.rows.len());
        assert!(serde_json::to_string(&page.rows).unwrap().len() < ANSWER_BYTES + 100);
        let more = page.more_rows;
        seen.extend(values(page).into_iter().map(|value| value[..2].to_owned()));
        if !more {
            break;
        }
    }
    assert_eq!(seen, (0..60).map(|n| format!("{n:02}")).collect::<Vec<_>>());
}

#[tokio::test]
async fn a_row_larger_than_an_answer_is_refused() {
    let (cursor, closed) = wide_cursor(vec![vec!["x".repeat(CELL_BYTES); 30]], 10, UNUSED);
    assert!(matches!(cursor.page().await, Err(AiError::Refused(_))));
    until_closed(&closed).await;
}

#[tokio::test]
async fn one_without_use_closes_and_so_does_one_that_is_dropped() {
    let (unused, closed) = cursor(numbers(5), 2, Duration::from_millis(10));
    unused.page().await.unwrap();
    until_closed(&closed).await;
    let (dropped, closed) = cursor(numbers(5), 2, UNUSED);
    dropped.page().await.unwrap();
    assert!(!closed.is_closed());
    drop(dropped);
    until_closed(&closed).await;
}

#[tokio::test]
async fn the_oldest_makes_room_and_a_closed_one_takes_none() {
    let cursors = Cursors::default();
    let mut kept = Vec::new();
    for _ in 0..=MAX_OPEN {
        let (cursor, closed) = cursor(numbers(5), 2, UNUSED);
        cursor.page().await.unwrap();
        kept.push((cursor.id.clone(), closed));
        cursors.keep(cursor);
    }
    until_closed(&kept[0].1).await;
    assert!(cursors.take(&kept[0].0).is_none());
    assert!(kept[1..].iter().all(|(_, closed)| !closed.is_closed()));

    let (ended, closed) = cursor(numbers(5), 2, Duration::from_millis(10));
    ended.page().await.unwrap();
    until_closed(&closed).await;
    let second = cursors.take(&kept[1].0).unwrap();
    cursors.keep(ended);
    cursors.keep(second);
    assert_eq!(cursors.open().len(), MAX_OPEN);
}

#[tokio::test]
async fn a_cursor_of_a_source_without_access_is_refused_and_closed() {
    let config_dir = std::env::temp_dir().join(format!("df-no-sources-{}", std::process::id()));
    let assistant = Assistant::new(&config_dir, Arc::new(MemoryStore::default()));
    let (cursor, closed) = cursor(numbers(5), 2, UNUSED);
    let page = assistant.page_of(cursor).await.unwrap();
    let id = page.cursor.unwrap();
    let refused = assistant.next_page(&id).await;
    assert!(matches!(refused, Err(AiError::NotShared(name)) if name == "shop"));
    until_closed(&closed).await;
    assert!(matches!(
        assistant.next_page(&id).await,
        Err(AiError::CursorGone(_))
    ));
}
