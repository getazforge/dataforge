//! Every saved data source, each with a core of its own: its sessions are opened on first
//! use and ended on request, and a server that does not answer holds up only its own.

use std::rc::Rc;
use std::sync::Arc;

use df_core::OpenSessions;
use df_core::connection::{ProfileError, ProfileStore, SavedProfile};
#[cfg(test)]
use forge_secrets::SecretStore;
use gpui_kit::{Context, EventEmitter};
use tokio::runtime::Handle;
use tokio::sync::{Mutex, Notify, mpsc};

#[cfg(test)]
use super::Command;
use super::password::{Question, Questions};
use super::worker::{self, Core};
use super::{ActiveSource, Backend, DataSource, Opener, PageSizes, SourceKey};

/// What the app says where it would connect, when nothing is saved.
pub const NO_SOURCE: &str = "No data sources";

/// What happened to the data sources.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceEvent {
    /// Some were added, renamed, moved, changed or removed.
    Listed,
    /// Every session of the source ended, with what was open on it. `reopen` when the
    /// user did not ask for it: the source was only changed.
    Ended { key: SourceKey, reopen: bool },
}

struct Listed {
    backend: Backend,
    /// As last read; `None` for a test's.
    saved: Option<SavedProfile>,
}

pub struct Sources {
    /// `None` without a configuration folder.
    store: Option<Arc<ProfileStore>>,
    /// In the order the user gave them.
    listed: Vec<Listed>,
    /// Why the saved ones could not be read.
    unreadable: Option<String>,
    /// Where the cores run; `None` in tests, which answer the requests themselves.
    cores: Option<Handle>,
    questions: mpsc::UnboundedSender<Question>,
    /// What the cores ask the user; the project on screen takes them.
    asked: Rc<Mutex<mpsc::UnboundedReceiver<Question>>>,
    pages: PageSizes,
    /// Told of each session that any source opens or ends.
    sessions_changed: Arc<Notify>,
    /// The requests of the sources a test has added.
    #[cfg(test)]
    unserved: Vec<(String, mpsc::UnboundedReceiver<Command>)>,
}

impl EventEmitter<SourceEvent> for Sources {}

impl Sources {
    /// The sources saved in `store`. Nothing connects yet.
    pub fn open(store: Option<ProfileStore>) -> anyhow::Result<Self> {
        let mut sources = Self::empty(store.map(Arc::new));
        sources.cores = Some(start_cores()?);
        sources.read(&[]);
        Ok(sources)
    }

    fn empty(store: Option<Arc<ProfileStore>>) -> Self {
        let (questions, asked) = mpsc::unbounded_channel();
        Self {
            store,
            listed: Vec::new(),
            unreadable: None,
            cores: None,
            questions,
            asked: Rc::new(Mutex::new(asked)),
            pages: PageSizes::default(),
            sessions_changed: Arc::default(),
            #[cfg(test)]
            unserved: Vec::new(),
        }
    }

    /// Where the sources are saved.
    pub fn store(&self) -> Option<&Arc<ProfileStore>> {
        self.store.as_ref()
    }

    pub fn iter(&self) -> impl Iterator<Item = &Backend> {
        self.listed.iter().map(|listed| &listed.backend)
    }

    /// The first source, or one that refuses every request when there is none.
    pub fn first(&self) -> Backend {
        self.iter().next().cloned().unwrap_or_else(|| {
            let why = self.unreadable.as_deref().unwrap_or(NO_SOURCE);
            Backend::refusing(String::new(), why)
        })
    }

    /// The source a tab was saved on: the first for one saved without any. One that is not
    /// saved any more refuses every request, and never gives its place to another.
    pub fn named(&self, name: &str) -> Backend {
        if name.is_empty() {
            return self.first();
        }
        let named = self.iter().find(|backend| backend.source_name() == name);
        named.cloned().unwrap_or_else(|| {
            Backend::refusing(name.to_owned(), &format!("There is no data source {name}"))
        })
    }

    /// Why there is no source to show; `None` while there is one.
    pub fn missing(&self) -> Option<&str> {
        let why = self.unreadable.as_deref().unwrap_or(NO_SOURCE);
        self.listed.is_empty().then_some(why)
    }

    /// Whether there is no source because none is saved, and not because the saved ones
    /// cannot be read.
    pub fn nothing_saved(&self) -> bool {
        self.store.is_some() && self.missing() == Some(NO_SOURCE)
    }

    /// Takes the sources as they are saved now. `renamed` has the names some had before
    /// with the ones they have.
    pub fn reload(&mut self, renamed: &[(String, String)], cx: &mut Context<Self>) {
        for key in self.read(renamed) {
            cx.emit(SourceEvent::Ended { key, reopen: true });
        }
        cx.emit(SourceEvent::Listed);
        cx.notify();
    }

    /// Answers with the sources whose sessions ended, as they are of another server now.
    fn read(&mut self, renamed: &[(String, String)]) -> Vec<SourceKey> {
        let Some(store) = self.store.clone() else {
            return Vec::new();
        };
        let profiles = match store.load_all() {
            Ok(profiles) => profiles,
            // Those there are go on as they were: the data sources window says why.
            Err(error) => {
                self.unreadable = Some(error.to_string());
                return Vec::new();
            }
        };
        self.unreadable = None;
        let mut before = std::mem::take(&mut self.listed);
        let mut ended = Vec::new();
        for saved in profiles {
            let source = ActiveSource {
                store: store.clone(),
                saved,
            };
            match take(&mut before, &source.saved, renamed) {
                Some(listed) => {
                    let changed = !listed.connects_as(&source.saved);
                    if changed {
                        listed.backend.end_sessions();
                        ended.push(listed.backend.key());
                    }
                    self.listed.push(listed.with(source));
                }
                None => self.add(source),
            }
        }
        for gone in before {
            gone.backend.remove();
            ended.push(gone.backend.key());
        }
        ended
    }

    /// The source `name`, if saving it as `saved` ends its sessions; `None` removes it.
    pub fn ended_by(&self, name: &str, saved: Option<&SavedProfile>) -> Option<SourceKey> {
        let mut listed = self.listed.iter();
        let listed = listed.find(|listed| listed.backend.source_name() == name)?;
        let goes_on = saved.is_some_and(|saved| listed.connects_as(saved));
        (!goes_on).then(|| listed.backend.key())
    }

    fn add(&mut self, source: ActiveSource) {
        let (commands, received) = mpsc::unbounded_channel();
        let shown = DataSource::from(&source.saved);
        let mut backend = Backend::new(SourceKey::next(), shown, commands, self.pages.clone());
        backend.sessions = self.new_sessions();
        let saved = Some(source.saved.clone());
        if let Some(cores) = &self.cores {
            let mut core = Core::new(source);
            core.page_size = self.pages.size.clone();
            core.questions = Questions::new(self.questions.clone());
            core.sessions = backend.sessions.clone();
            cores.spawn(worker::serve(core, received));
        } else {
            #[cfg(test)]
            self.unserved.push((backend.source_name(), received));
        }
        self.listed.push(Listed { backend, saved });
    }

    fn new_sessions(&self) -> Arc<OpenSessions<Opener>> {
        Arc::new(OpenSessions::telling(self.sessions_changed.clone()))
    }

    /// Told of each session that any source opens or ends, for one list at a time.
    pub fn sessions_changed(&self) -> Arc<Notify> {
        self.sessions_changed.clone()
    }

    /// Lists the source where `other` is, and saves the order.
    pub fn move_to(
        &mut self,
        key: SourceKey,
        other: SourceKey,
        cx: &mut Context<Self>,
    ) -> Result<(), ProfileError> {
        let position = |key| self.iter().position(|backend| backend.key() == key);
        let (Some(from), Some(to), Some(store)) = (position(key), position(other), &self.store)
        else {
            return Ok(());
        };
        let mut names: Vec<_> = self.iter().map(Backend::source_name).collect();
        let moved = names.remove(from);
        names.insert(to, moved);
        let names: Vec<_> = names.iter().map(String::as_str).collect();
        store.set_order(&names)?;
        self.reload(&[], cx);
        Ok(())
    }

    /// Ends every session of the source; the next request opens others.
    pub fn disconnect(&mut self, key: SourceKey, cx: &mut Context<Self>) {
        if let Some(backend) = self.iter().find(|backend| backend.key() == key) {
            backend.end_sessions();
            cx.emit(SourceEvent::Ended { key, reopen: false });
        }
    }

    /// Ends the sessions of every source, as when the project closes.
    pub fn disconnect_all(&self) {
        self.iter().for_each(Backend::end_sessions);
    }

    /// What the sessions ask the user, for one project at a time.
    pub fn questions(&self) -> Rc<Mutex<mpsc::UnboundedReceiver<Question>>> {
        self.asked.clone()
    }

    /// Keeps the passwords in `secrets` from now on.
    #[cfg(test)]
    pub fn set_store(&mut self, config_dir: &std::path::Path, secrets: Arc<dyn SecretStore>) {
        self.store = Some(Arc::new(super::profile_store(config_dir, secrets)));
    }

    /// Asks in place of a core.
    #[cfg(test)]
    pub fn asks(&self) -> mpsc::UnboundedSender<Question> {
        self.questions.clone()
    }

    /// The requests of the source `name`, which was added while the test ran.
    #[cfg(test)]
    pub fn take_requests(&mut self, name: &str) -> mpsc::UnboundedReceiver<Command> {
        let position = self.unserved.iter().position(|(added, _)| added == name);
        self.unserved.remove(position.expect("it was added")).1
    }

    /// The sources saved in `store`, with nothing behind them.
    #[cfg(test)]
    pub fn unserved(store: Option<ProfileStore>) -> Self {
        let mut sources = Self::empty(store.map(Arc::new));
        sources.read(&[]);
        sources
    }
}

#[cfg(test)]
impl From<Vec<Backend>> for Sources {
    fn from(backends: Vec<Backend>) -> Self {
        let mut sources = Self::empty(None);
        for mut backend in backends {
            backend.sessions = sources.new_sessions();
            let saved = None;
            sources.listed.push(Listed { backend, saved });
        }
        sources
    }
}

#[cfg(test)]
impl From<Backend> for Sources {
    fn from(backend: Backend) -> Self {
        Self::from(vec![backend])
    }
}

impl Listed {
    /// Whether the sessions open now would be opened alike on `saved`: its name, its label
    /// and where its secrets are change none of them, nor does a certificate trusted since:
    /// they passed stricter checks.
    fn connects_as(&self, saved: &SavedProfile) -> bool {
        self.saved.as_ref().is_some_and(|known| {
            let mut known = known.profile.clone();
            known.config.name.clone_from(&saved.profile.config.name);
            known.password.clone_from(&saved.profile.password);
            if let (Some(known), Some(saved)) = (&mut known.ssh, &saved.profile.ssh) {
                known.secret.clone_from(&saved.secret);
            }
            let trusted = &mut known.config.trusted_certificate;
            if trusted.is_none() {
                trusted.clone_from(&saved.profile.config.trusted_certificate);
            }
            known == saved.profile
        })
    }

    fn with(self, source: ActiveSource) -> Self {
        let saved = Some(source.saved.clone());
        self.backend.take(source);
        Self { saved, ..self }
    }
}

/// Takes the source that is saved as `saved` now out of `known`.
fn take(
    known: &mut Vec<Listed>,
    saved: &SavedProfile,
    renamed: &[(String, String)],
) -> Option<Listed> {
    let config = &saved.profile.config;
    let from = renamed.iter().find(|(_, to)| *to == config.name);
    let name = match from {
        Some((from, _)) => from,
        // The one that had this name has another now, and this is a new one.
        None if renamed.iter().any(|(from, _)| *from == config.name) => return None,
        None => &config.name,
    };
    let position = known.iter().position(|listed| {
        let backend = &listed.backend;
        backend.source_name() == *name && backend.engine() == config.engine
    })?;
    Some(known.remove(position))
}

/// The runtime every core shares, on threads of its own for as long as the app runs.
fn start_cores() -> std::io::Result<Handle> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("df-core")
        .enable_all()
        .build()?;
    let handle = runtime.handle().clone();
    std::thread::Builder::new()
        .name("df-core".into())
        .spawn(move || runtime.block_on(std::future::pending::<()>()))?;
    Ok(handle)
}
