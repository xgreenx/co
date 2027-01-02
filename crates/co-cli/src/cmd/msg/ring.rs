//! What the ringer reads of the company and of this machine.

use std::{
    collections::{
        BTreeSet,
        HashMap,
    },
    fmt::Display,
    fs::{
        self,
        File,
    },
    io::{
        self,
        Read as _,
        Seek,
        SeekFrom,
    },
    path::{
        Path,
        PathBuf,
    },
    sync::Arc,
    time::SystemTime,
};

use co_core::{
    Clock,
    CompanySession,
    Home,
    IfThere as _,
    LeadsGroup as _,
    Pid,
    Presence,
    Refusal,
    SessionRecord,
    SessionRecords,
    Sessions,
    SessionsError,
    Wakes,
};
use co_messages::members::{
    KeptStaff,
    Members,
};
use co_session::{
    conversation::Reads,
    cuts,
    session::SessionId,
    transcript::Transcript,
    turns::By,
};
use co_store::{
    roster::{
        Directory,
        Roster,
    },
    settings::Settings,
    store::ReadStore,
};
use co_watch::{
    calls::KnowsSizes,
    conversations::Conversations,
    ring::{
        Cuts,
        Processes,
        RingState,
        Staff,
        Staffed,
    },
};
use jiff::Timestamp;
use rustix::process::{
    Pid as RawPid,
    Signal,
    kill_process_group,
};
use serde::Deserialize;

use crate::cmd::counted::Counted;

/// The staff as the store's roster and tasks say now, read again at each [`Staff::read`].
pub struct Company {
    /// The store.
    pub store: Arc<ReadStore>,
    /// Its tasks and roster as last read.
    pub kept: Arc<KeptStaff>,
    /// The company's settings, which tell what each member never takes.
    pub settings: Settings,
    /// Where the conversations of the members lie.
    pub conversations: Conversations,
}

impl Staff for Company {
    /// The tasks and the roster as they stand; with tasks that do not read, no member is found, and the roster is read
    /// alone, so the owner's hold still ends the wakes that run.
    fn read(&self) -> Box<dyn Staffed + '_> {
        let (directory, roster) = match self.kept.members() {
            Ok(Members { directory, roster }) => (Some(directory), Some(roster)),
            Err(error) => {
                tracing::warn!(%error, "co_cli::cmd::msg::ring: the tasks did not read; no member is found");
                let roster = Roster::of(&*self.store)
                    .inspect_err(|error| tracing::warn!(%error, "co_cli::cmd::msg::ring: the roster did not read"))
                    .ok();
                (None, roster.map(Arc::new))
            }
        };
        Box::new(Read {
            directory,
            roster,
            company: self,
        })
    }
}

/// The staff as one read of the store found it: none of each that did not read.
struct Read<'c> {
    directory: Option<Arc<Directory>>,
    roster: Option<Arc<Roster>>,
    company: &'c Company,
}

impl Staffed for Read<'_> {
    /// A member of an open or closed task, or a standing one; with tasks that do not read, none.
    fn is_member(&self, session: &CompanySession) -> bool {
        self.directory
            .as_ref()
            .is_some_and(|directory| directory.names.contains_key(session.as_str()))
    }

    /// A roster that does not read names no member a Claude one, so no wake starts on a guess.
    fn is_claude(&self, session: &CompanySession) -> bool {
        self.roster
            .as_ref()
            .is_some_and(|roster| roster.is_claude(session.as_str()))
    }

    fn off(&self, session: &CompanySession) -> bool {
        self.roster
            .as_ref()
            .and_then(|roster| roster.by_session(session.as_str()))
            .is_some_and(|member| {
                self.company
                    .settings
                    .now()
                    .limits
                    .off(&member.name)
                    .is_some()
            })
    }

    fn current(
        &self,
        session: &CompanySession,
        last: Option<&SessionId>,
    ) -> Option<SessionId> {
        let running = self
            .roster
            .as_ref()
            .and_then(|roster| roster.running.get(session.as_str()));
        let Some(running) = running else {
            return last.cloned();
        };
        let last = last.map(ToString::to_string);
        running.after(last.as_deref()).parse().ok()
    }

    fn folder(&self, session: &CompanySession) -> Option<PathBuf> {
        let folder = self.roster.as_ref()?.folders.get(session.as_str());
        folder.map(PathBuf::from).filter(|folder| folder.is_dir())
    }

    fn takes_work(&self, session: &CompanySession) -> bool {
        self.roster.as_ref().is_some_and(|roster| {
            let member = roster.by_session(session.as_str());
            member.is_some_and(|member| roster.rest_of(&member.name).is_none())
        })
    }

    fn is_exchanging(&self, session: &CompanySession) -> bool {
        self.roster.as_ref().is_some_and(|roster| {
            let conversations = &self.company.conversations;
            let under_way = conversations.is_under_way(roster, session.as_str());
            under_way.unwrap_or_else(|error| {
                tracing::warn!(%error, "co_cli::cmd::msg::ring: whose chat is exchanged did not read; its member is woken");
                false
            })
        })
    }

    fn held(&self) -> Option<bool> {
        self.roster
            .as_ref()
            .map(|roster| roster.full_hold().is_some())
    }
}

/// This Mac's processes, Claude Code's records and transcripts of them, and the members' cuts they tell.
pub struct Machine {
    home: Home,
    kept: Arc<KeptStaff>,
    reads: Reads,
    /// The clock a cut is judged at.
    clock: Arc<dyn Clock + Send + Sync>,
}

/// How much of a transcript's end is read for its last turn's ending: the entries after the last answer are a few
/// small records.
const TAIL: u64 = 256 * 1024;

/// A transcript line as far as it says whether the plan's usage limit ended the turn.
#[derive(Deserialize)]
struct Entry {
    #[serde(rename = "type")]
    kind: String,
    #[serde(rename = "isApiErrorMessage", default)]
    api_error: bool,
    #[serde(default)]
    error: Option<String>,
}

impl Entry {
    /// The transcript's last assistant entry within its last [`TAIL`] bytes: the turn's last answer, or the API error
    /// that ended it.
    fn last_assistant(path: &Path) -> io::Result<Option<Entry>> {
        let mut file = File::open(path)?;
        let start = file.metadata()?.len().saturating_sub(TAIL);
        file.seek(SeekFrom::Start(start))?;
        let mut tail = Vec::new();
        file.read_to_end(&mut tail)?;
        // A tail cut inside a line starts with that line's rest, which parses as no entry.
        Ok(tail
            .split(|byte| *byte == b'\n')
            .rev()
            .filter_map(|line| serde_json::from_slice::<Entry>(line).ok())
            .find(|entry| entry.kind == "assistant"))
    }

    /// An API error of the plan's usage limit.
    fn limited(&self) -> bool {
        self.api_error && self.error.as_deref() == Some("rate_limit")
    }
}

impl Machine {
    /// The machine `home` runs on, its cuts judged over the staff `kept` reads, at `clock`'s time.
    pub fn of(
        home: Home,
        kept: Arc<KeptStaff>,
        clock: Arc<dyn Clock + Send + Sync>,
    ) -> Machine {
        Machine {
            home,
            kept,
            reads: Reads::default(),
            clock,
        }
    }

    /// What `member` does, by the records of `sessions` and its last wake here.
    pub fn presence(&self, member: &str, sessions: &Sessions) -> Presence {
        let woke = Wakes::of(&self.home).woken_at(member);
        sessions.presence(member, SessionRecord::alive, woke.is_some())
    }

    /// The transcript files of `conversation`, one per project folder it is in.
    fn transcripts(&self, conversation: &SessionId) -> Vec<PathBuf> {
        let folder = self.home.claude_projects();
        let name = conversation.file_name();
        let listed = fs::read_dir(&folder).if_there().and_then(|projects| {
            let projects = projects.into_iter().flatten();
            projects
                .map(|project| Ok(project?.path().join(&name)))
                .collect::<io::Result<Vec<PathBuf>>>()
        });
        let mut paths = listed.unwrap_or_else(|error| {
            tracing::warn!(path = %folder.display(), %error, "co_cli::cmd::msg::ring: the transcripts did not list");
            Vec::new()
        });
        paths.retain(|path| path.is_file());
        paths
    }

    /// The tokens that the longest live conversation of `member` holds by `sessions`; none where none is known.
    fn size(&self, member: &str, sessions: &Sessions) -> Option<u64> {
        let conversations = sessions.conversations(member);
        let ids = conversations.filter_map(|one| one.parse::<SessionId>().ok());
        let sizes = ids.map(|conversation| {
            let files = self.transcripts(&conversation).into_iter();
            let read = files.filter_map(|path| {
                Transcript::at(path.clone())
                    .context()
                    .inspect_err(|error| {
                        tracing::warn!(path = %path.display(), %error, "co_cli::cmd::msg::ring: how long a conversation is was not read");
                    })
                    .ok()
                    .flatten()
            });
            // One in which the model was not called yet is empty.
            read.max().unwrap_or_default()
        });
        sizes.max()
    }

    /// The cuts as they stand: over the standing members and the managers, as the ringer's kept staff last read them,
    /// each judged in its current conversation.
    fn kept_staff(&self) -> Result<cuts::Staff, Refusal> {
        let unread =
            |e: &dyn Display| Refusal::new(format!("the cuts did not read: {e}"));
        let Members { directory, roster } =
            self.kept.members().map_err(|e| unread(&e))?;
        Self::staff(&self.home, &directory, &roster).map_err(|e| unread(&e))
    }

    /// The cuts of `directory`'s staff on the machine `home` runs on: counted over
    /// the standing members and the managers, each judged in its current conversation, with `roster`'s lifts.
    pub fn staff(
        home: &Home,
        directory: &Directory,
        roster: &Roster,
    ) -> Result<cuts::Staff, Refusal> {
        let state = RingState::read(&RingState::file(home))?;
        let records = SessionRecords(home.claude_sessions()).all()?;
        let counted = Counted::of(&state, &records, directory, &[]);
        Ok(counted.staff(
            roster,
            home.claude_projects(),
            home.co().display().to_string(),
        ))
    }
}

/// The cuts as one read of the staff found them, each member's marks read when it is asked about.
struct Judged<'a> {
    staff: cuts::Staff,
    reads: &'a Reads,
    now: SystemTime,
}

impl Cuts for Judged<'_> {
    fn cut(&self, session: &CompanySession) -> bool {
        self.staff
            .at(self.now, self.reads)
            .stopped(session.as_str())
            .is_some()
    }
}

/// Cuts that did not read: every member counts as cut.
struct Unjudged;

impl Cuts for Unjudged {
    fn cut(&self, _: &CompanySession) -> bool {
        true
    }
}

impl KnowsSizes for Machine {
    fn sizes(&self, members: &BTreeSet<&str>) -> HashMap<String, u64> {
        let sessions = self
            .records()
            .inspect_err(|error| {
                tracing::warn!(%error, "co_cli::cmd::msg::ring: no conversation's length is known");
            })
            .unwrap_or_default();
        let sizes = members.iter().filter_map(|member| {
            Some(((*member).to_owned(), self.size(member, &sessions)?))
        });
        sizes.collect()
    }
}

impl Processes for Machine {
    fn records(&self) -> Result<Sessions, SessionsError> {
        SessionRecords(self.home.claude_sessions()).all()
    }

    fn alive(&self, record: &SessionRecord) -> bool {
        record.alive()
    }

    fn started(&self, pid: u32) -> Option<String> {
        Pid(i32::try_from(pid).ok()?)
            .read()
            .map(|process| process.start().started)
    }

    fn end(&self, pid: u32, hard: bool) -> io::Result<()> {
        let group = i32::try_from(pid)
            .ok()
            .and_then(RawPid::from_raw)
            .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
        if hard {
            group.kill_group();
            return Ok(());
        }
        kill_process_group(group, Signal::TERM).map_err(io::Error::from)
    }

    /// The first `cwd` of a transcript of `conversation`, in any project, that is a folder.
    fn folder(&self, conversation: &SessionId) -> Option<PathBuf> {
        self.transcripts(conversation)
            .into_iter()
            .filter_map(|path| {
                Transcript::at(path.clone())
                    .folder()
                    .inspect_err(|error| {
                        tracing::warn!(path = %path.display(), %error, "co_cli::cmd::msg::ring: the transcript did not read");
                    })
                    .ok()?
            })
            .map(PathBuf::from)
            .find(|cwd| cwd.is_dir())
    }

    fn limited(&self, conversation: &SessionId) -> bool {
        self.transcripts(conversation).iter().any(|path| {
            Entry::last_assistant(path)
                .inspect_err(|error| {
                    tracing::warn!(path = %path.display(), %error, "co_cli::cmd::msg::ring: the transcript did not read");
                })
                .ok()
                .flatten()
                .is_some_and(|entry| entry.limited())
        })
    }

    fn last_typed(
        &self,
        conversation: &SessionId,
        since: Timestamp,
    ) -> Option<Timestamp> {
        let files = self.transcripts(conversation).into_iter();
        let turns = files.filter_map(|path| {
            Transcript::at(path.clone())
                .turns(since, Timestamp::MAX)
                .inspect_err(|error| {
                    tracing::warn!(path = %path.display(), %error, "co_cli::cmd::msg::ring: the transcript did not read");
                })
                .ok()
        });
        let typed = turns.flatten().filter(|turn| turn.by == By::Person);
        typed.map(|turn| turn.at).max()
    }

    /// A member counts as cut until its cuts read.
    fn cuts(&self) -> Box<dyn Cuts + '_> {
        match self.kept_staff() {
            Ok(staff) => Box::new(Judged {
                staff,
                reads: &self.reads,
                now: SystemTime::from(self.clock.now()),
            }),
            Err(error) => {
                tracing::warn!(%error, "co_cli::cmd::msg::ring: a member counts as cut until its cuts read");
                Box::new(Unjudged)
            }
        }
    }
}
