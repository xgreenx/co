//! The daemon's `update.failed` route, which tells the managers what stopped an update.

use crate::cmd::update::{
    BUILDS,
    Failed,
    FailedRoute,
    Told,
};
use co_core::{
    At,
    Clock,
    Home,
    IfThere as _,
    MANAGER,
    Refusal,
    Replace as _,
    WATCHER,
    Whole as _,
    daemon::Serves,
};
use co_messages::{
    members::Staff,
    messages::{
        mailroom::Mailroom,
        record::{
            Record,
            Sent,
            Wake,
        },
        room::Room,
    },
    send::{
        Secrets,
        Sending,
    },
};
use std::{
    fs::{
        self,
        File,
    },
    io::{
        self,
        Read as _,
        Seek as _,
        SeekFrom,
    },
    path::{
        Path,
        PathBuf,
    },
    sync::{
        Arc,
        Mutex,
    },
};

/// How many of the update log's last lines the managers' message carries.
const TAIL: usize = 10;
/// How far from its end the update log is read for them.
const TAIL_BYTES: u64 = 16 << 10;

/// The daemon's [`FailedRoute`] handler: the watcher's message to the managers, worded from the failure's step and
/// tree, with the last lines of the update log, which it reads itself. It keeps the failure told last in a file of
/// the daemon's own, so the same tree and step again, as each merge on main meets it, tells nobody.
pub struct Managers {
    room: Arc<Room>,
    staff: Arc<dyn Staff>,
    secrets: Arc<dyn Secrets>,
    clock: Arc<dyn Clock + Send + Sync>,
    log: PathBuf,
    told: PathBuf,
    last: Mutex<Option<Failed>>,
}

impl Managers {
    /// The handler over `msg.send`'s mailroom, staff, clock and credential check, which leaves out a log tail holding
    /// a credential. It reads the update log under `home` and keeps the failure told last under `state`, the daemon's
    /// own folder.
    pub fn of(sending: &Sending, home: &Home, state: &Path) -> Managers {
        let told = state.join("update-told.json");
        let last = fs::read_to_string(&told)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok());
        Managers {
            room: Arc::clone(&sending.room),
            staff: Arc::clone(&sending.staff),
            secrets: Arc::clone(&sending.secrets),
            clock: Arc::clone(&sending.clock),
            log: home.work().join(BUILDS).join("update.log"),
            told,
            last: Mutex::new(last),
        }
    }

    /// Tells the managers of `failed`, unless it is the failure they were told of last.
    pub fn tell(&self, failed: &Failed) -> Result<Told, Refusal> {
        let mut last = self.last.lock().whole();
        if last.as_ref() == Some(failed) {
            return Ok(Told::Before);
        }
        let at: At = self.clock.now().into();
        let to = self.staff.reach()?.directory.resolve(MANAGER)?;
        let text = format!(
            "{failed}\n\nThe last lines of {}:\n{}",
            self.log.display(),
            self.tail()
        );
        let staged = |mailroom: &Mailroom| {
            let sent = Sent {
                id: mailroom.next_id(),
                at,
                sender: WATCHER.to_owned(),
                name: WATCHER.to_owned(),
                to,
                address: MANAGER.to_owned(),
                text: text.trim_end().to_owned(),
                meeting: None,
                notice: false,
                no_deadline: false,
                answer: false,
                reply: None,
                asks_back: false,
                acts: Vec::new(),
                files: Vec::new(),
                moved_from: None,
                follows: None,
                offer: false,
                wake: Some(Wake::Now),
                about: None,
                from: None,
                teller: None,
            };
            Ok::<_, Refusal>((vec![Record::Sent(sent)], ()))
        };
        self.room.append(staged, |_, ()| ()).map_err(|e| {
            e.or(|e| Refusal::new(format!("the message did not log: {e}")))
        })?;
        *last = Some(failed.clone());
        if let Err(e) = self.keep(failed) {
            tracing::warn!(
                path = %self.told.display(),
                error = %e,
                "co daemon: update.failed: the failure told was not kept, so a restarted daemon tells it again"
            );
        }
        Ok(Told::Now)
    }

    /// The update log's last lines, from its last [`TAIL_BYTES`]: empty when there is no log, and left out when they
    /// hold a credential.
    fn tail(&self) -> String {
        let read = || -> io::Result<String> {
            let mut log = File::open(&self.log)?;
            log.seek(SeekFrom::End(0))?;
            let end = log.stream_position()?;
            log.seek(SeekFrom::Start(end.saturating_sub(TAIL_BYTES)))?;
            let mut bytes = Vec::new();
            log.read_to_end(&mut bytes)?;
            Ok(String::from_utf8_lossy(&bytes).into_owned())
        };
        let text = match read().if_there() {
            Ok(Some(text)) => text,
            Ok(None) => return String::new(),
            Err(e) => {
                tracing::warn!(path = %self.log.display(), error = %e, "co daemon: update.failed: the log was not read");
                return String::new();
            }
        };
        let lines: Vec<&str> = text.lines().collect();
        let first = lines.len().saturating_sub(TAIL);
        let tail = lines.into_iter().skip(first).collect::<Vec<_>>().join("\n");
        match self.secrets.secret(&tail) {
            Some(_) => "(left out: they hold a credential)".to_owned(),
            None => tail,
        }
    }

    /// Writes `failed` as the failure told last, whole or not at all.
    fn keep(&self, failed: &Failed) -> io::Result<()> {
        self.told.replace_with(&serde_json::to_vec(failed)?)
    }
}

impl Serves for Managers {
    type Route = FailedRoute;
    type Error = Refusal;

    fn serve(&self, failed: Failed) -> Result<Told, Refusal> {
        self.tell(&failed)
    }
}
