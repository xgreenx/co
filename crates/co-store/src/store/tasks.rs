//! Tasks on the store's disk, and the writes that open a task and append its events.

use std::{
    cell::OnceCell,
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fs,
    io::ErrorKind,
    sync::Arc,
};

use co_core::{
    At,
    Body,
    Build,
    Created,
    Event,
    FileStamp,
    IfThere as _,
    Routing,
    Whole as _,
};
use co_github::NoCarry;
use co_sys::Used;
use jiff::Timestamp;

use super::{
    CURRENT,
    HEADS,
    Kept,
    ROTATE_AT,
    ReadStore,
    Store,
    StoreError,
    UNSEEN,
    Write,
    hold::LOOK,
    turn::{
        LOCK,
        Turn,
    },
};
use crate::{
    Template,
    index::{
        Closed,
        Index,
        Lines,
    },
    log::LogRow as _,
    order::{
        Change,
        OrderError,
        Orders,
    },
    plan::Plan,
    roster::{
        FOLDER,
        Roster,
        RosterError,
        Session,
    },
    steps::{
        RowSteps,
        StepsError,
    },
    task::{
        Carries,
        Entry,
        Judged,
        Listing,
        LoadError,
        Task,
        TaskFile,
        Tasks,
    },
};

/// A look of the index at each log.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Followed {
    /// The number of the store's lock before it: no write was at work.
    turn: Turn,
    at: Timestamp,
}

/// The folder of the templates a new task's hand-written files start from, in the build folder.
const TEMPLATES: &str = "templates/task";

/// Who writes a task's events, and what its `status.md` reads them with: the routing's questions and the carries that
/// decide which verdicts count.
pub struct Writer<'w, C: Carries + ?Sized> {
    /// The session writing.
    pub session: &'w Session,
    /// The routing, for the triage questions' words.
    pub routing: &'w Routing,
    /// Which earlier verdicts count at a PR's commit, asked only for the PR the written event judges. Where it cannot
    /// tell, the event is written all the same and `status.md` says that the PR's turn is not known.
    pub carry: &'w mut C,
}

impl<C: Carries + ?Sized> Writer<'_, C> {
    /// The same writer, for one write more.
    pub fn again(&mut self) -> Writer<'_, C> {
        Writer {
            session: self.session,
            routing: self.routing,
            carry: &mut *self.carry,
        }
    }
}

impl Tasks for ReadStore {
    fn place(&self) -> String {
        self.root.display().to_string()
    }

    fn read(&self, path: &str) -> Result<Option<Vec<u8>>, StoreError> {
        self.disk(path)
    }

    fn folders(&self) -> Result<BTreeSet<String>, StoreError> {
        if self.git {
            self.check_out()?;
        }
        Ok(self
            .names()?
            .into_iter()
            .filter(|name| self.root.join(name).join(CURRENT).is_file())
            .collect())
    }

    fn parts(&self, task_id: &str) -> Result<Vec<String>, StoreError> {
        let folder = self.root.join(task_id);
        let unread = |source| StoreError::Io {
            path: folder.clone(),
            source,
        };
        let mut parts = Vec::new();
        for entry in fs::read_dir(&folder)
            .if_there()
            .map_err(unread)?
            .into_iter()
            .flatten()
        {
            let entry = entry.map_err(unread)?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let Some(number) = TaskFile::log_part(&name) else {
                continue;
            };
            // A link's target is not ours, as for every other file.
            if entry.file_type().map_err(unread)?.is_file() {
                parts.push((number, name));
            }
        }
        parts.sort();
        Ok(parts.into_iter().map(|(_, name)| name).collect())
    }

    /// Each task as the store's index has it, so only a log that changed since the last ask is read. A last line cut
    /// short, which [`Tasks::load`] refuses, is left out until its write ends; a log that cannot be read is an error.
    fn tasks(&self) -> Result<Listing, StoreError> {
        Ok(self.index()?.listing())
    }

    /// The task as the store's index has it, which reads its log again once that changed, and no other. One that the index
    /// does not have is loaded, and that says why.
    fn shared(&self, task_id: &str) -> Result<Arc<Task>, LoadError> {
        let kept = match Task::is_id(task_id) {
            true => Index::follow_one(&mut self.index.lock().whole(), self, task_id)?,
            false => None,
        };
        kept.map_or_else(|| self.load(task_id).map(Arc::new), Ok)
    }

    /// The plan as the store keeps it, read again once its file changed.
    fn plan(&self, task_id: &str) -> Result<Arc<Plan>, StoreError> {
        let path = format!("{task_id}/{}", TaskFile::Plan);
        let mut kept = self.read_plans.lock().whole();
        let kept = kept.entry(task_id.to_owned()).or_default();
        self.unchanged(kept, &path, || {
            Ok(Plan::from(self.text_at(&path)?.as_str()))
        })
    }

    /// The steps as the store keeps them, read again once their file changed.
    fn steps(&self, task_id: &str) -> Result<Arc<RowSteps>, StepsError> {
        let path = format!("{task_id}/{}", TaskFile::Steps);
        let mut kept = self.read_steps.lock().whole();
        let kept = kept.entry(task_id.to_owned()).or_default();
        self.unchanged(kept, &path, || RowSteps::read(self, task_id))
    }

    /// The orders as the store keeps them, read again once their log changed.
    fn orders(&self) -> Result<Arc<Orders>, OrderError> {
        let mut kept = self.read_orders.lock().whole();
        self.unchanged(&mut kept, &Change::path(), || Orders::read(self))
    }

    /// Whether the disk holds a file spelt `path`, each part as its folder lists it and none a link: a disk that
    /// ignores case, the Mac's, opens `T-0001/Intake.md` and `./T-0001/intake.md` as `T-0001/intake.md`, and a folder
    /// reached through a link opens its target's files, paths no git tree holds.
    fn listed(&self, path: &str) -> Result<bool, StoreError> {
        let mut folder = self.root.clone();
        for part in path.split('/') {
            let unread = |source| StoreError::Io {
                path: folder.clone(),
                source,
            };
            let mut entries = match fs::read_dir(&folder) {
                Err(e)
                    if matches!(
                        e.kind(),
                        ErrorKind::NotFound | ErrorKind::NotADirectory
                    ) =>
                {
                    return Ok(false)
                }
                entries => entries.map_err(unread)?,
            };
            let names = entries.try_fold(false, |found, entry| {
                Ok(found || entry?.file_name() == part)
            });
            if !names.map_err(unread)? {
                return Ok(false);
            }
            folder.push(part);
            if folder.is_symlink() {
                return Ok(false);
            }
        }
        Ok(self.disk(path)?.is_some())
    }
}

impl Tasks for Store {
    fn place(&self) -> String {
        self.reading().place()
    }

    fn read(&self, path: &str) -> Result<Option<Vec<u8>>, StoreError> {
        self.reading().read(path)
    }

    fn folders(&self) -> Result<BTreeSet<String>, StoreError> {
        self.reading().folders()
    }

    fn parts(&self, task_id: &str) -> Result<Vec<String>, StoreError> {
        self.reading().parts(task_id)
    }

    fn tasks(&self) -> Result<Listing, StoreError> {
        self.reading().tasks()
    }

    fn shared(&self, task_id: &str) -> Result<Arc<Task>, LoadError> {
        self.reading().shared(task_id)
    }

    fn plan(&self, task_id: &str) -> Result<Arc<Plan>, StoreError> {
        self.reading().plan(task_id)
    }

    fn steps(&self, task_id: &str) -> Result<Arc<RowSteps>, StepsError> {
        self.reading().steps(task_id)
    }

    fn orders(&self) -> Result<Arc<Orders>, OrderError> {
        self.reading().orders()
    }

    fn listed(&self, path: &str) -> Result<bool, StoreError> {
        self.reading().listed(path)
    }
}

impl Tasks for Write<'_> {
    fn place(&self) -> String {
        self.store.place()
    }

    /// The task as the store's index has it, with the lines that this write adds: nobody else writes while the lock holds,
    /// so one that this write looked up stands. One whose last line has no end is read whole, and refused.
    fn load(&self, task_id: &str) -> Result<Task, LoadError> {
        let id = self.spelt(task_id)?;
        let kept = match self.index.get() {
            Some(index) => index.whole(id),
            None => {
                let mut index = self.store.index.lock().whole();
                match index.follows(id) {
                    true => {
                        Index::follow_one(&mut index, self.store, id)?;
                        index.whole(id)
                    }
                    // Nobody read it here before, so a look at its log tells nothing of what it has to read.
                    false => None,
                }
            }
        };
        let Some(task) = kept else {
            return self.load_log(id);
        };
        let path = format!("{id}/{CURRENT}");
        let added = self.added(&path).unwrap_or_default();
        let events = self.events_in(path, added)?;
        self.grown(Arc::unwrap_or_clone(task), events)
    }

    fn read(&self, path: &str) -> Result<Option<Vec<u8>>, StoreError> {
        Write::read(self, path)
    }

    fn folders(&self) -> Result<BTreeSet<String>, StoreError> {
        let mut folders = self.store.folders()?;
        folders.extend(self.added_folders());
        Ok(folders)
    }

    fn parts(&self, task_id: &str) -> Result<Vec<String>, StoreError> {
        self.store.parts(task_id)
    }

    /// Whether the store lists `path`, as its folder spells it and through no link, or this write adds to it.
    fn listed(&self, path: &str) -> Result<bool, StoreError> {
        Ok(self.added(path).is_some() || self.store.listed(path)?)
    }

    /// The plan as the store keeps it; read through this write where it changed it.
    fn plan(&self, task_id: &str) -> Result<Arc<Plan>, StoreError> {
        match self.changes(&format!("{task_id}/{}", TaskFile::Plan)) {
            true => Ok(Arc::new(Plan::from(
                self.text(task_id, TaskFile::Plan)?.as_str(),
            ))),
            false => self.store.plan(task_id),
        }
    }

    /// The steps as the store keeps them; read through this write where it changed them.
    fn steps(&self, task_id: &str) -> Result<Arc<RowSteps>, StepsError> {
        match self.changes(&format!("{task_id}/{}", TaskFile::Steps)) {
            true => RowSteps::read(self, task_id).map(Arc::new),
            false => self.store.steps(task_id),
        }
    }

    /// The orders as the store keeps them; read through this write where it changed them.
    fn orders(&self) -> Result<Arc<Orders>, OrderError> {
        match self.changes(&Change::path()) {
            true => Orders::read(self).map(Arc::new),
            false => self.store.orders(),
        }
    }

    /// The task as the store keeps it; read through this write where it changed it.
    fn shared(&self, task_id: &str) -> Result<Arc<Task>, LoadError> {
        let mut changed = self
            .changed_paths()
            .filter_map(|path| path.split('/').next());
        match changed.any(|task| task == task_id) {
            true => self.load(task_id).map(Arc::new),
            false => self.store.shared(task_id),
        }
    }

    /// The tasks as the store's index keeps them, looked up once for this write: nobody else writes while the lock
    /// holds. Those that this write changes are read through it.
    fn tasks(&self) -> Result<Listing, StoreError> {
        let index = match self.index.get() {
            Some(index) => index,
            None => {
                let read = self.store.index()?;
                self.index.get_or_init(|| read)
            }
        };
        let mut listing = index.listing();
        let changed = self
            .changed_paths()
            .filter_map(|path| path.split('/').next());
        let own: BTreeSet<String> = changed
            .filter(|name| Task::is_id(name))
            .map(str::to_owned)
            .collect();
        listing.tasks.retain(|task| !own.contains(&task.id));
        for id in own {
            listing.broken.remove(&id);
            match self.load(&id) {
                Ok(task) => {
                    let at = listing.tasks.partition_point(|other| other.id < task.id);
                    listing.tasks.insert(at, Arc::new(task));
                }
                Err(LoadError::Store(error)) => return Err(error),
                Err(error) => {
                    listing.broken.insert(id, error.to_string());
                }
            }
        }
        Task::tell_writers(&mut listing.tasks);
        Ok(listing)
    }
}

impl ReadStore {
    /// What `read` makes of the file at `path`: as `kept` holds it, and read again once that file changed. Whoever asks
    /// holds the lock of `kept` through the read, so two that ask at once read it once.
    fn unchanged<T, E: From<StoreError>>(
        &self,
        kept: &mut Option<Kept<T>>,
        path: &str,
        read: impl FnOnce() -> Result<T, E>,
    ) -> Result<Arc<T>, E> {
        self.see(path)?;
        // Looked at before the read: a write between the two makes the next ask read again.
        let file = self.root.join(path);
        let stamp = FileStamp::of(&file)
            .map_err(|source| StoreError::Io { path: file, source })?;
        if let Some((at, held)) = kept
            && *at == stamp
        {
            return Ok(Arc::clone(held));
        }
        let new = Arc::new(read()?);
        *kept = Some((stamp, Arc::clone(&new)));
        Ok(new)
    }

    /// The index of every task as the store holds it now. Where each write goes through this program, the logs are looked at
    /// again once the lock's number moved; an edit by hand, which moves none, shows within [`LOOK`].
    pub fn index(&self) -> Result<Arc<Index>, StoreError> {
        let mut index = self.index.lock().whole();
        if !self.applied {
            Index::follow(&mut index, self)?;
            return Ok(Arc::clone(&index));
        }
        // Read before the logs: a write that lands meanwhile moves it.
        let turn = Turn::at(&self.root.join(LOCK)).map_err(|e| self.io(LOCK, e))?;
        let now = self.now();
        let mut followed = self.followed.lock().whole();
        let stands = followed.as_ref().is_some_and(|followed| {
            turn == Some(followed.turn) && now.duration_since(followed.at) < LOOK
        });
        if !stands {
            *followed = None;
            Index::follow(&mut index, self)?;
            let whole = turn.filter(|turn| turn.is_whole());
            *followed = whole.map(|turn| Followed { turn, at: now });
        }
        Ok(Arc::clone(&index))
    }

    /// The roster as the store holds it now, read again once its file changed.
    pub fn roster(&self) -> Result<Arc<Roster>, RosterError> {
        if self.git {
            self.check_out()?;
        }
        let mut kept = self.roster.lock().whole();
        self.unchanged(&mut kept, &format!("{FOLDER}/{CURRENT}"), || {
            Roster::of(self)
        })
    }

    /// How each task's log stands, by the task's id.
    pub(crate) fn stamps(&self) -> Result<BTreeMap<String, FileStamp>, StoreError> {
        if self.git {
            self.check_out()?;
        }
        let mut stamps = BTreeMap::new();
        let names = self.names()?;
        self.see_names(&names);
        for id in names.into_iter().filter(|name| Task::is_id(name)) {
            if let Some(stamp) = self.stamp_at(&id)? {
                stamps.insert(id, stamp);
            }
        }
        Used::looks(stamps.len());
        Ok(stamps)
    }

    /// How the log of the task `id` stands; none where it has none.
    pub(crate) fn stamp(&self, id: &str) -> Result<Option<FileStamp>, StoreError> {
        if self.git {
            self.check_out()?;
        }
        Used::looks(1);
        self.stamp_at(id)
    }

    fn stamp_at(&self, id: &str) -> Result<Option<FileStamp>, StoreError> {
        self.see(&format!("{id}/{CURRENT}"))?;
        let path = self.root.join(id).join(CURRENT);
        let read = match fs::metadata(&path) {
            Ok(file) if file.is_file() => FileStamp::told_by(&file).map(Some),
            Ok(_) => Ok(None),
            // A name that is no folder holds no log.
            Err(e)
                if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) =>
            {
                Ok(None)
            }
            Err(e) => Err(e),
        };
        read.map_err(|source| StoreError::Io { path, source })
    }

    /// The task `task_id` as the index keeps it, and what of its log is closed: a last line without its end counts once it
    /// reads as an event, since a write still under way leaves half of one. `before`, the task as the index had it, takes the
    /// new lines alone where the log begins as it was read; where it does not, the closed parts are not read again.
    pub(crate) fn kept(
        &self,
        task_id: &str,
        before: Option<(Arc<Task>, Closed)>,
    ) -> Result<(Task, Closed), LoadError> {
        let path = format!("{task_id}/{CURRENT}");
        let own = |mut data: Vec<u8>| {
            let ended = data
                .iter()
                .rposition(|byte| *byte == b'\n')
                .map_or(0, |end| end + 1);
            if Event::from_json(&String::from_utf8_lossy(&data[ended..])).is_err() {
                data.truncate(ended);
            }
            self.events_in(path.clone(), &data)
        };
        if let Some((task, closed)) = before {
            let data = self.disk(&path)?.ok_or_else(|| self.no_task(task_id))?;
            if self.parts(task_id)? == closed.parts {
                let open = Lines::of(&data);
                let rest = closed.open.as_ref().and_then(|lines| lines.rest(&data));
                // A line that is no event is told by its number in the whole log.
                let next = rest.and_then(|rest| own(rest.to_vec()).ok());
                let task = match next {
                    Some(next) => self.grown(Arc::unwrap_or_clone(task), next)?,
                    None => {
                        let mut events = task.events[..closed.events].to_vec();
                        events.extend(own(data)?);
                        self.fold(task_id, events)?
                    }
                };
                return Ok((task, Closed { open, ..closed }));
            }
        }
        let mut files = self.log(task_id)?;
        let last = files.pop().ok_or_else(|| self.no_task(task_id))?;
        // In the middle of a cut these are not all the parts, so the next look reads the whole log again.
        let names = files.iter().filter_map(|file| file.path.rsplit('/').next());
        let parts = names.map(str::to_owned).collect();
        let mut events = self.events_of(files)?;
        let closed = Closed {
            parts,
            events: events.len(),
            open: Lines::of(&last.data),
        };
        events.extend(own(last.data)?);
        Ok((self.fold(task_id, events)?, closed))
    }

    /// The names the store's folder lists; none while the folder does not exist. Any other failure to list it is an
    /// error, so a reader never takes an unreadable store for an empty one.
    pub(crate) fn names(&self) -> Result<Vec<String>, StoreError> {
        let Some(entries) =
            fs::read_dir(&self.root)
                .if_there()
                .map_err(|source| StoreError::Io {
                    path: self.root.clone(),
                    source,
                })?
        else {
            return Ok(Vec::new());
        };
        entries
            .map(|entry| {
                entry
                    .map(|entry| entry.file_name().to_string_lossy().into_owned())
                    .map_err(|source| StoreError::Io {
                        path: self.root.clone(),
                        source,
                    })
            })
            .collect()
    }
}

impl Store {
    /// Writes the event `decide` takes from the task's state under the store lock; a refusal from it writes nothing. A
    /// message or a PR verdict also appends `text` to the PR's thread, in the same commit.
    pub fn append<E: From<LoadError> + From<StoreError>>(
        &self,
        task_id: &str,
        mut decide: impl FnMut(&Task) -> Result<Body, E>,
        mut writer: Writer<'_, impl Carries + ?Sized>,
        text: Option<&str>,
    ) -> Result<Task, E> {
        self.write(|write| {
            let body = decide(&write.load(task_id)?)?;
            Ok(write.append(task_id, body, writer.again(), text)?)
        })
    }

    /// Writes each event `decide` takes from the task's state, in one write, until it takes none: a second writer that
    /// decided the same finds it written and writes nothing. `decide` reads the store's other files through the write,
    /// as it has them under the lock; a refusal from it writes nothing, not even the events it took before.
    pub fn advance<E: From<LoadError> + From<StoreError>>(
        &self,
        task_id: &str,
        mut decide: impl FnMut(&Write<'_>, &Task) -> Result<Option<Body>, E>,
        mut writer: Writer<'_, impl Carries + ?Sized>,
    ) -> Result<Task, E> {
        self.write(|write| write.advance(task_id, &mut decide, writer.again()))
    }

    /// Leaves the `status.md` of each task that has an event origin's branch lacks, as the task now reads, in one commit;
    /// none where each reads so already. The newest commit that holds no event without its `status.md`: a write that lands
    /// right after has its own left by the next call.
    pub(crate) fn leave_statuses(&self, routing: &Routing) -> Result<String, StoreError> {
        let mut args = vec!["log", "--format=", "--name-only"];
        args.extend(UNSEEN);
        let (held, left) = self.write_here(|write| {
            // Read under the store's lock, so no event is in the one and not in the other.
            let held = self.run(&["rev-parse", HEADS], None)?.trim().to_owned();
            let paths = self.run(&args, None)?;
            let folders = paths
                .lines()
                .filter_map(|path| path.strip_suffix(CURRENT)?.strip_suffix('/'));
            let tasks: BTreeSet<&str> = folders.filter(|folder| Task::is_id(folder)).collect();
            let mut left = false;
            for id in tasks {
                match write.load(id) {
                    Ok(task) => {
                        let status = task.status(routing, &mut NoCarry).into_bytes();
                        if self.disk(&format!("{id}/{}", TaskFile::Status))?.as_ref() != Some(&status) {
                            write.status.insert(id.to_owned(), status);
                            left = true;
                        }
                    }
                    Err(error) => tracing::warn!(task = id, %error, "co-store: a task's status.md stays as it was"),
                }
            }
            if left {
                write.kinds.push("status".to_owned());
            }
            Ok::<_, StoreError>((held, left))
        })?;
        if !left {
            return Ok(held);
        }
        // Nobody else writes while the lock holds, so the commit after `held` is the one with the statuses.
        let since = self.run(
            &[
                "rev-list",
                "--reverse",
                "--first-parent",
                &format!("{held}..{HEADS}"),
            ],
            None,
        )?;
        Ok(since.lines().next().map_or(held, str::to_owned))
    }

    /// The closed part that takes over `held`, what the task's log at `path` holds, once that passed [`ROTATE_AT`]: the
    /// one a cut that never ended left, else the next free number. None for any other file.
    pub(crate) fn closes(
        &self,
        path: &str,
        held: &[u8],
    ) -> Result<Option<String>, StoreError> {
        let Some((task_id, CURRENT)) = path.split_once('/') else {
            return Ok(None);
        };
        if !Task::is_id(task_id) || held.len() <= ROTATE_AT || !held.ends_with(b"\n") {
            return Ok(None);
        }
        let last = self.parts(task_id)?.pop();
        if let Some(name) = &last {
            let part = format!("{task_id}/{name}");
            if self
                .disk(&part)?
                .is_some_and(|half| held.starts_with(&half))
            {
                return Ok(Some(part));
            }
        }
        let number = last.and_then(|name| TaskFile::log_part(&name)).unwrap_or(0);
        // A link or a folder holds its number too.
        let free = |part: &String| fs::symlink_metadata(self.root.join(part)).is_err();
        Ok((number..=u64::MAX)
            .skip(1)
            .map(|number| format!("{task_id}/{}", TaskFile::part_name(number)))
            .find(free))
    }
}

impl Write<'_> {
    /// Whether it changes the file at `path`.
    fn changes(&self, path: &str) -> bool {
        self.changed_paths().any(|changed| changed == path)
    }

    /// Opens the task `created` under the next free id: its hand-written files from the build's templates, `$id`,
    /// `$title`, `$goal` and `$repos` filled in, and its creation as the first event.
    pub fn create(
        &mut self,
        created: Created,
        goal: &str,
        writer: Writer<'_, impl Carries + ?Sized>,
        build: &Build,
    ) -> Result<Task, LoadError> {
        let task_id = format!("T-{:04}", self.next_number()?);
        let folder = build.path().join(TEMPLATES);
        let mut templates: Vec<_> = fs::read_dir(&folder)
            .map_err(|source| StoreError::Io {
                path: folder.clone(),
                source,
            })?
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|e| e == "md"))
            .collect();
        templates.sort();
        let repos_text = created.repos.join(", ");
        let values = [
            ("id", task_id.as_str()),
            ("title", created.title.as_str()),
            ("goal", goal),
            ("repos", repos_text.as_str()),
        ];
        let mut texts = Vec::with_capacity(templates.len());
        for template in templates {
            let text =
                fs::read_to_string(&template).map_err(|source| StoreError::Io {
                    path: template.clone(),
                    source,
                })?;
            let name = template
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            if name == TaskFile::Intake.name() && !Template(&text).holds("goal") {
                return Err(LoadError::Goalless { template });
            }
            texts.push((name, text));
        }
        for (name, text) in texts {
            self.add(
                &format!("{task_id}/{name}"),
                &Template(&text).safe_substitute(&values),
            )?;
        }
        self.append(&task_id, created.into(), writer, None)
    }

    /// Appends each event `decide` takes from the task's state, until it takes none, as one part of this write, so a
    /// command's own writes and the steps they decide land in one commit. `decide` reads the store's other files
    /// through the write. A refusal from it returns with the events taken before it still in the write; a caller that
    /// passes the refusal on drops the write whole.
    pub fn advance<E: From<LoadError>>(
        &mut self,
        task_id: &str,
        mut decide: impl FnMut(&Write<'_>, &Task) -> Result<Option<Body>, E>,
        mut writer: Writer<'_, impl Carries + ?Sized>,
    ) -> Result<Task, E> {
        let mut task = self.load(task_id)?;
        while let Some(body) = decide(self, &task)? {
            task = self.append(task_id, body, writer.again(), None)?;
        }
        Ok(task)
    }

    /// Appends one event to a task's log, and to the PR's thread `text` for a message or a verdict on a PR the task
    /// links; leaves its `status.md` as the task now reads, where no publisher does.
    pub fn append(
        &mut self,
        task_id: &str,
        body: Body,
        writer: Writer<'_, impl Carries + ?Sized>,
        text: Option<&str>,
    ) -> Result<Task, LoadError> {
        let task_id = self.spelt(task_id)?.to_owned();
        // Read only for a body that names a change: the first event of a task has none to read yet.
        let stands = || self.store.aside(|| self.shared(&task_id));
        let before = OnceCell::new();
        let number_of = |pr: &_| {
            let task: &Result<Arc<Task>, LoadError> = before.get_or_init(stands);
            task.as_ref().ok()?.shown.get(pr).copied()
        };
        let body = body.by_first_name(number_of);
        let before = before.into_inner().transpose()?;
        let event = Event {
            at: At::from(self.now()),
            session: writer.session.id.clone(),
            body,
        };
        if let Body::PrHelped(help) = &event.body {
            let task = self.store.aside(|| self.shared(&task_id))?;
            let change = help.url.of(&*task).first().into_owned();
            let path = format!("{task_id}/{}", Task::thread_path(&change));
            let new = Write::read(self, &path)?.is_none();
            self.add(&path, &Task::help_entry(event.at, (&change, help), new))?;
        }
        if let Some(entry) = Entry::of(&event) {
            let before = match before {
                Some(before) => before,
                None => self.store.aside(|| self.shared(&task_id))?,
            };
            if let Some(name) = entry.subject().of(&*before).first().change()
                && before.prs.contains_key(&name)
            {
                let path = format!("{task_id}/{}", Task::thread_path(&name));
                let new = Write::read(self, &path)?.is_none();
                self.add(
                    &path,
                    &before.thread_entry(&entry, text.unwrap_or_default(), new),
                )?;
            }
        }
        let line = event.to_json().map_err(LoadError::Unwritten)?;
        self.add(&format!("{task_id}/{CURRENT}"), &format!("{line}\n"))?;
        let task = self.store.aside(|| self.load(&task_id))?;
        if !self.store.publishes() {
            let status = task.status(
                writer.routing,
                &mut Judged::of(&task, &event.body, writer.carry),
            );
            self.status.insert(task_id.clone(), status.into_bytes());
        }
        self.kinds.push(format!("{task_id}: {}", event.body.kind()));
        Ok(task)
    }

    /// The first folder of each path this write adds to.
    fn added_folders(&self) -> impl Iterator<Item = String> {
        self.added_paths()
            .filter_map(|path| path.split('/').next())
            .map(str::to_owned)
    }

    /// One more than the highest task number on disk or in this write; none past the highest a number can be.
    fn next_number(&self) -> Result<u64, StoreError> {
        let mut names = self.store.names()?;
        self.store.see_names(&names);
        names.extend(self.added_folders());
        let highest = names
            .iter()
            .filter(|name| Task::is_id(name))
            .filter_map(|name| {
                name.get(2..).and_then(|digits| digits.parse::<u64>().ok())
            })
            .max();
        highest
            .unwrap_or(0)
            .checked_add(1)
            .ok_or_else(|| StoreError::NoNumber {
                root: self.store.root.clone(),
            })
    }
}
