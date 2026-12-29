//! `restart_app`: save the open query tab, then read it back with a new store, as the
//! next start of the app would.

use std::io;
use std::net::TcpListener;
use std::sync::Arc;

use anyhow::anyhow;
use df_core::connection::{PasswordStorage, ProfileStore, SavedProfile};
use df_core::{Caret, SavedTab, WorkspaceStore};
use forge_secrets::MemoryStore;

use super::{Check, OpError, OpOutcome, OpResult, Params, report_checks};
use crate::case::Case;
use crate::env::Env;

const PROJECT: &str = "conformance";

pub fn run(env: &Env, case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["tab"])?;
    let params = params.mapping("tab")?;
    params.only(&["connection", "text", "caret"])?;
    let [line, column] = params.indexes("caret")?[..] else {
        return Err(OpError::Failed(anyhow!("`caret` is [line, column]")));
    };
    let tab = SavedTab {
        data_source: params.str("connection")?.to_owned(),
        text: params.str("text")?.to_owned(),
        caret: Caret { line, column },
    };

    let folder = env
        .work_dir
        .join(format!("restart-app-{}", std::process::id()));
    if folder.exists() {
        std::fs::remove_dir_all(&folder)?;
    }

    // The saved connection of the tab points at a port of this process, so that any
    // attempt to open it shows up here without asking a server.
    let server = TcpListener::bind("127.0.0.1:0")?;
    server.set_nonblocking(true)?;
    let mut profile = env.profile(&tab.data_source)?;
    profile.config.port = server.local_addr()?.port();
    ProfileStore::new(&folder, Arc::new(MemoryStore::default())).save(
        &SavedProfile {
            profile,
            storage: PasswordStorage::Never,
            ai_access: Default::default(),
        },
        None,
    )?;

    WorkspaceStore::new(&folder).save(PROJECT, std::slice::from_ref(&tab))?;
    let restored = WorkspaceStore::new(&folder).load(PROJECT)?;
    let connected = match server.accept() {
        Ok(_) => true,
        Err(err) if err.kind() == io::ErrorKind::WouldBlock => false,
        Err(err) => return Err(err.into()),
    };
    std::fs::remove_dir_all(&folder)?;

    let report = report_checks(case, |report| match report {
        "the tab is open, bound to pg-a, text unchanged, caret at line 2 column 5" => {
            Some(Check::new(
                restored == std::slice::from_ref(&tab)
                    && tab.data_source == "pg-a"
                    && tab.caret == Caret { line: 2, column: 5 },
                format!("restored: {restored:?}"),
            ))
        }
        "no connection is opened until something is executed" => Some(Check::new(
            !connected
                && restored
                    .iter()
                    .any(|restored| restored.data_source == tab.data_source),
            format!(
                "after loading {restored:?}, the server of `{}` was {}",
                tab.data_source,
                if connected { "reached" } else { "not reached" }
            ),
        )),
        _ => None,
    });
    Ok(OpOutcome {
        report,
        ..OpOutcome::default()
    })
}
