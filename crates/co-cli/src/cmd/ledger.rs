//! `decision`, `recall`, `needs`, `remind`, `note`, `gripe` and `gripes`: the owner's decisions word for word, what waits
//! on the owner, the owner's reminders, the notes members are shown, and what cost members time.

pub mod decision;
pub mod gripes;
mod known;
mod remind;

use self::{
    decision::{
        Added,
        DecisionCommand,
        PutDifferences,
    },
    gripes::{
        GripeArgs,
        GripesArgs,
        GripesCommand,
    },
    known::Known,
};
use super::{
    awaited::Listed,
    hook::heard::Transcripts,
    memory::propose::Told,
    msg::ANSWER,
    note::NoteCommand,
};
use clap::{
    Args,
    Subcommand,
};
use co_core::{
    At,
    Build,
    ClosedTasks,
    Config,
    DecisionId,
    DifferenceId,
    Home,
    IfThere as _,
    MANAGER,
    Refusal,
    ReminderId,
    Repo,
    ScopedAnswer as _,
    StoreJson,
    TaskId,
    daemon::{
        Caller,
        Daemon,
        Handler,
        Reply,
        Route,
        ask,
    },
};
use co_ledger::{
    Day,
    Guide,
    Projects,
    decisions::{
        Asker,
        Hits,
        Ledger,
        Moment,
        Recall,
        Relay,
        Unit,
    },
};
use co_memory::{
    Model,
    SearchFiles,
};
use co_messages::{
    answer::Identify,
    awaited::Item,
    envelope::{
        InboxAsk,
        InboxRoute,
        Outgoing,
        Received,
    },
    messages::room::Room,
    queue::QueueCheck,
};
use co_reader::Screen;
use co_review::plan::Planned;
use co_store::{
    called::called,
    order::Subtask,
    roster::{
        Absent,
        Directory,
        Roster,
        Session,
    },
    settings::Settings,
    stamp::UtcDay as _,
    store::{
        ReadStore,
        Store,
    },
    task::{
        Listing,
        Task,
        TaskFile,
        Tasks,
    },
};
use co_watch::waiting::Waiting;
use jiff::{
    Timestamp,
    civil::Date,
};
use serde::{
    Deserialize,
    Serialize,
};
use serde_json::value::RawValue;
use std::{
    collections::{
        BTreeMap,
        BTreeSet,
        HashSet,
    },
    fmt,
    fs,
    io,
    ops::Deref,
    path::PathBuf,
    process::ExitCode,
    sync::Arc,
    thread,
};

use crate::{
    Checked,
    Command,
    Context,
    about::About,
};

/// `decision`, `recall`, `needs`, `remind`, `note`, `gripe` and `gripes`.
#[derive(Debug, Subcommand)]
pub enum LedgerArgs {
    /// The owner's decisions word for word, which co recall finds (manager).
    #[command(subcommand)]
    Decision(DecisionCommand),
    /// What the owner already decided about these terms, word for word, before anyone asks again.
    Recall(RecallArgs),
    /// What waits on the owner: merges, blocking issues, reminders, questions, reviews and our stale PRs.
    Needs(NeedsArgs),
    /// Dated reminders for the owner (manager), and later looks at rows that ended (any member).
    #[command(subcommand)]
    Remind(RemindCommand),
    /// Notes members are shown: send one back to its reader, end it, or say what brings it.
    #[command(subcommand)]
    Note(NoteCommand),
    /// Name what cost you time or was bad in your work, such as a long queue for tests.
    Gripe(GripeArgs),
    /// What cost the members time or was bad, the dearest first; `end` answers one (manager).
    Gripes(GripesArgs),
}

/// `co recall`.
#[derive(Debug, Args)]
pub struct RecallArgs {
    /// Words or an id. A quoted phrase also matches by its words, whatever their endings; an exact phrase ranks first.
    /// Four of five hits hold the owner's words, the fifth is the best row without them. Each says what it holds,
    /// `[exact phrase]` or `[2 of 7 words]`: a hit on only some words is weak evidence that the owner ruled.
    #[arg(required_unless_present = "topics")]
    pub terms: Vec<String>,
    /// Also messages and threads, which only relay the owner; of the messages, only those to or from you.
    #[arg(long)]
    pub all: bool,
    /// How many records to print; the members' notes that fit all stand, one line each.
    #[arg(long, default_value_t = RECORDS)]
    pub limit: usize,
    /// Only the topics the members' notes answer to, as a session's start prints them; nothing when there are none.
    #[arg(long, conflicts_with_all = ["terms", "all", "limit", "repo"])]
    pub topics: bool,
    /// Of the members' notes only those about this repository, `owner/name`, or learned there.
    #[arg(long)]
    pub repo: Option<Repo>,
}

/// `co needs`.
#[derive(Debug, Args)]
pub struct NeedsArgs {
    /// Every section, as JSON for the board's Needs you pane.
    #[arg(long)]
    pub json: bool,
}

/// `co remind`'s subcommands.
#[derive(Clone, Debug, Subcommand)]
pub enum RemindCommand {
    /// A reminder due on a date.
    Add(RemindAdd),
    /// Postpone a reminder to a new date.
    Move(RemindMove),
    /// Mark a reminder done; it leaves the board.
    Done(RemindDone),
}

/// `co remind add`.
#[derive(Clone, Debug, Args)]
pub struct RemindAdd {
    /// YYYY-MM-DD.
    pub due: Day,
    /// What to do; for a later look, what to see and the number to compare it with.
    pub text: String,
    /// The issue or PR it is about.
    #[arg(long)]
    pub link: Option<String>,
    /// The row, such as T-0001/Menu, that is looked at again that day. It is closed or closes without waiting for the
    /// look; you are asked for it that day, or another member of your role once you are gone.
    #[arg(long, conflicts_with = "link")]
    pub row: Option<Subtask>,
}

/// `co remind move`.
#[derive(Clone, Debug, Args)]
pub struct RemindMove {
    /// R-….
    pub id: ReminderId,
    /// YYYY-MM-DD.
    pub due: Day,
}

/// `co remind done`.
#[derive(Clone, Debug, Args)]
pub struct RemindDone {
    /// R-….
    pub id: ReminderId,
    /// Of a later look: it still works, and this was seen.
    #[arg(long, conflicts_with = "fails")]
    pub seen: Option<String>,
    /// Of a later look: it works no more, and why. The lead of the row's task hears it.
    #[arg(long)]
    pub fails: Option<String>,
}

/// The task files recall reads before meetings, in the order ties keep.
const TASK_FILES: [TaskFile; 4] = [
    TaskFile::Intake,
    TaskFile::Plan,
    TaskFile::Discovery,
    TaskFile::Questions,
];

/// The store's own messages, older than the daemon's log, which `recall --all` reads before it; nothing writes them.
const MESSAGES: &str = "messages";

/// How many records a search prints, best first.
const RECORDS: usize = 5;

/// What ends every answer to a question: how well the records match does not tell whether one of them answers.
const NONE_FITS: &str = "\nNone of these fits? Then recall has no answer: look in the code and the verdicts, or ask \
your team lead.\n";
/// The same where a place was not searched.
const NOT_ALL_SEARCHED: &str = "\nNone of these fits? The answer may stand in what was not searched, above. Else look in the \
                                code and the verdicts, or ask your team lead.\n";

/// What a `recall --all` that matched nothing adds: the daemon holds the mail and shows a member only its
/// own, so a quote relayed to others is not searched.
const OWN_MAIL_ONLY: &str = "messages: only those to or from you were searched\n";

impl Command for LedgerArgs {
    fn queue(&self) -> QueueCheck {
        match self {
            LedgerArgs::Recall(_)
            | LedgerArgs::Needs(_)
            | LedgerArgs::Gripes(GripesArgs { answer: None, .. })
            | LedgerArgs::Decision(DecisionCommand::List(_) | DecisionCommand::Show(_)) => {
                QueueCheck::Read
            }
            LedgerArgs::Decision(_)
            | LedgerArgs::Remind(_)
            | LedgerArgs::Note(_)
            | LedgerArgs::Gripe(_)
            | LedgerArgs::Gripes(_) => QueueCheck::Forward,
        }
    }

    /// A record is about no pull request and no row.
    fn about(&self) -> Option<About> {
        Some(About::default())
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let company = &ctx.company;
        let writes = || Pen::of(company, company.store(&checked)?);
        let reads = || Office::of(company, company.reader()?);
        // What was written stands: a failure to tell of it never reads as one that wrote nothing.
        let built =
            |planned: Option<&(TaskId, Vec<Planned>)>| -> Result<String, Refusal> {
                let Some((task, planned)) = planned else {
                    return Ok(String::new());
                };
                let mut told = Vec::new();
                let post = company.tell_planned(
                    &mut told,
                    company.store(&checked)?,
                    task,
                    planned,
                );
                let mut printed = String::from_utf8_lossy(&told).into_owned();
                if let Err(error) = post {
                    printed.push_str(&format!(
                    "the rows of {task} stand, and their members are not told: {error}\n"
                ));
                }
                Ok(printed)
            };
        // Sends each notice, none from a copy of the store, and says how each went.
        let told = |notices: Vec<Outgoing>| -> String {
            let notices = notices.iter().filter(|_| company.copy_folder().is_none());
            notices
                .map(|notice| match company.deliver(notice) {
                    Ok(sent) => format!("told: {sent}\n"),
                    Err(error) => format!("not told: {}: {error}\n", notice.address),
                })
                .collect()
        };
        // Puts each difference from `order` that the owner was not asked about yet.
        // None is told from a copy of the store.
        let tell = |notice: &Outgoing| match company.copy_folder() {
            None => company.deliver(notice),
            Some(_) => Err(Refusal::new("this is a copy of the store")),
        };
        let puts = || -> Result<PutDifferences<'_>, Refusal> {
            Ok(PutDifferences {
                store: company.reader()?,
                build: company.build(),
                tell: &tell,
                daemon: company.daemon(),
                task: None,
            })
        };
        let put = |order: DecisionId, task: Option<&TaskId>, new: &[DifferenceId]| {
            PutDifferences { task, ..puts()? }.put(&[order], new)
        };
        let printed = match self {
            LedgerArgs::Decision(DecisionCommand::Add(add)) => {
                let recorded = match add.run(
                    &writes()?,
                    company.daemon()?,
                    |named| {
                        let hearing = company.hearing(company.reader()?)?;
                        hearing.chat(&company.session()?.id)?.message(named)
                    },
                    || company.new_pin(),
                )? {
                    Added::Asked(asked) => {
                        ctx.out.write_all(asked.to_string().as_bytes()).ok();
                        return Ok(ExitCode::FAILURE);
                    }
                    Added::Recorded(recorded) => recorded,
                };
                let mut printed = recorded.to_string();
                printed.push_str(&built(recorded.planned.as_ref())?);
                printed.push_str(&told(recorded.notices()));
                if let Some(word) = &recorded.word {
                    printed.push_str(&put(recorded.decision.id, None, &word.new)?);
                }
                printed
            }
            LedgerArgs::Decision(DecisionCommand::Work(work)) => {
                let worked = work.run(&writes()?, || company.new_pin())?;
                let mut printed = format!("{worked}{}", built(worked.planned.as_ref())?);
                if let Some(word) = &worked.word {
                    printed.push_str(&put(worked.decision.id, None, &word.new)?);
                    printed.push_str(&puts()?.put_findings(&word.replied)?);
                }
                printed
            }
            LedgerArgs::Decision(DecisionCommand::Word(word)) => {
                let given = word.run(&writes()?, company.daemon())?;
                let new = given.as_ref().map_or(&[][..], |given| &given.new);
                let put = put(word.id, word.task.as_ref(), new)?;
                let replied = given.as_ref().map_or(&[][..], |given| &given.replied);
                let called = puts()?.put_findings(replied)?;
                given.map_or_else(String::new, |given| given.to_string()) + &put + &called
            }
            LedgerArgs::Decision(DecisionCommand::Confirm(confirm)) => {
                let order = confirm.asks_the_owner();
                let mut printed = confirm.run(&writes()?, company.daemon())?;
                if let Some(order) = order {
                    printed.push_str(&put(order, None, &[])?);
                }
                printed
            }
            LedgerArgs::Decision(DecisionCommand::None(none)) => {
                let called = none.run(&writes()?)?;
                format!("{called}{}", told(called.notices()))
            }
            LedgerArgs::Decision(DecisionCommand::Fix(fix)) => fix.run(&writes()?)?,
            LedgerArgs::Decision(DecisionCommand::Sort(sort)) => sort.run(&writes()?)?,
            LedgerArgs::Decision(DecisionCommand::End(end)) => end.run(&writes()?)?,
            LedgerArgs::Decision(DecisionCommand::List(list)) => list.run(&reads()?)?,
            LedgerArgs::Decision(DecisionCommand::Show(show)) => {
                show.run(&reads()?, company.daemon())?
            }
            LedgerArgs::Decision(DecisionCommand::Tie(tie)) => {
                tie.run(&writes()?, || {
                    let hearing = company.hearing(company.reader()?)?;
                    hearing.chat(&company.session()?.id)
                })?
            }
            LedgerArgs::Recall(recall) => recall.run(&reads()?, company.daemon()?)?,
            LedgerArgs::Needs(needs) => needs.run(company.daemon()?)?,
            LedgerArgs::Remind(remind) => {
                let reminded = remind.run(&writes()?)?;
                let mut printed = reminded.to_string();
                if let Some(broken) =
                    reminded.broken.filter(|_| company.copy_folder().is_none())
                {
                    printed.push_str(&match broken.tell(company) {
                        Ok(sent) => format!("told: {sent}\n"),
                        Err(error) => {
                            format!("the lead of {} is not told: {error}\n", broken.row)
                        }
                    });
                }
                printed
            }
            LedgerArgs::Gripe(gripe) => gripe.run(&writes()?)?,
            LedgerArgs::Gripes(GripesArgs { answer: None, all }) => {
                GripesArgs::list(all, &reads()?)?
            }
            LedgerArgs::Gripes(GripesArgs {
                answer: Some(GripesCommand::End(end)),
                ..
            }) => {
                let answered = end.run(&writes()?)?;
                let said = answered.to_string();
                said + &told(answered.told)
            }
            LedgerArgs::Note(note) => {
                let pen = writes()?;
                note.run(&pen, |event| {
                    let closed = company.build().closed_tasks().map_err(|error| {
                        Refusal::new(format!("the closed tasks: {error}"))
                    })?;
                    let screen = Screen {
                        approvals: &pen.config.approvals,
                        closed: &closed,
                    };
                    Told::of(event, &Transcripts::of(company, pen.store)?, &screen)
                })?
            }
        };
        // Standard output may be closed; what was written is in the store either way.
        ctx.out.write_all(printed.as_bytes()).ok();
        Ok(ExitCode::SUCCESS)
    }
}

/// Where a ledger command runs: the company's store, the caller's session, the build, the `docs/decisions.md` recall
/// reads, and the moment it runs at.
pub struct Office<'o> {
    /// The company's store.
    pub store: &'o ReadStore,
    /// The caller's session.
    pub session: &'o Session,
    /// The caller's home, which holds the model that searches the notes by meaning.
    pub home: &'o Home,
    /// The build, whose briefs say which roles owe an answer on what they learned.
    pub build: &'o Build,
    /// The company's decision record, read when it is a file.
    pub decisions_md: PathBuf,
    /// Now.
    pub now: At,
}

impl Office<'_> {
    /// Who of the staff runs no task and gets no notice, as the build's limits have it.
    fn gone(&self) -> Result<Absent, Refusal> {
        let limits = self.build.limits().map_err(Refusal::of)?;
        Ok(Roster::of(self.store)?.gone(&limits))
    }

    /// Where `member`, a session, reads a word about `row`: by name where they lead work, else at the row, or with the lead
    /// who has it by now. Once the row is over, the lead of its task reads it, else the managers.
    fn reads_of(
        &self,
        directory: &Directory,
        member: &str,
        row: &Subtask,
    ) -> Result<String, Refusal> {
        if directory.leads_work(member) {
            return Ok(member.to_owned());
        }
        let task = self.store.load(row.task.as_str())?;
        let plan = self.store.plan(&task.id)?;
        if let Some(open) = plan.open_row(&row.row).filter(|_| task.open()) {
            let roster = Roster::of(self.store)?;
            return Ok(task.reader_of(&open, &row.to_string(), &roster));
        }
        Ok(task.lead(&self.gone()?).unwrap_or(MANAGER).to_owned())
    }
}

/// The company's tasks and members, read once for a whole search, and the tasks that stay with their members.
pub(crate) struct Staffed {
    tasks: Listing,
    directory: Directory,
    closed: ClosedTasks,
}

impl Staffed {
    /// The tasks and members of `store`, `build` naming the closed ones.
    pub(crate) fn of(store: &ReadStore, build: &Build) -> Result<Staffed, Refusal> {
        let tasks = store.tasks()?;
        let directory = Directory::of(tasks.iter(), &Roster::of(store)?);
        Ok(Staffed {
            tasks,
            directory,
            closed: build.closed_tasks()?,
        })
    }

    /// Whether `session` may read what the task `id` keeps.
    pub(crate) fn shows(&self, id: &str, session: &Session) -> bool {
        let shows = |task| self.directory.shows(task, session, &self.closed);
        self.closed.named(id).is_none() || self.task(id).is_some_and(shows)
    }

    /// Whether `session` is on the task `id`.
    pub(crate) fn is_on(&self, id: &str, session: &str) -> bool {
        let task = self.task(id);
        task.is_some_and(|task| task.members.contains_key(session))
    }

    /// The task `id`, when its log reads.
    fn task(&self, id: &str) -> Option<&Task> {
        self.tasks.iter().find(|task| task.id == id)
    }
}

/// An office with what a write there needs: the store that writes, and the credential patterns a text is checked for.
pub struct Pen<'o> {
    /// The office, over the same store.
    pub office: Office<'o>,
    /// The company's store.
    pub store: &'o Store,
    /// The build's tables.
    pub config: &'o Config,
}

impl<'o> Pen<'o> {
    /// The pen of `company`'s caller over `store`.
    fn of(company: &'o crate::Company<'_>, store: &'o Store) -> Result<Pen<'o>, Refusal> {
        Ok(Pen {
            office: Office::of(company, store.reading())?,
            store,
            config: company.config()?,
        })
    }
}

impl<'o> Deref for Pen<'o> {
    type Target = Office<'o>;

    fn deref(&self) -> &Office<'o> {
        &self.office
    }
}

impl<'o> Office<'o> {
    /// The office of `company`'s caller over `store`.
    fn of(
        company: &'o crate::Company<'_>,
        store: &'o ReadStore,
    ) -> Result<Office<'o>, Refusal> {
        Ok(Office {
            store,
            session: company.session()?,
            home: company.home()?,
            build: company.build(),
            decisions_md: company.build().decisions_md(),
            now: At::from(company.now()),
        })
    }
}

impl Office<'_> {
    /// The caller's name on the staff, or its session when it is no member.
    pub fn caller(&self) -> Result<String, Refusal> {
        Ok(Directory::caller(self.store, self.session)?)
    }

    /// The caller as recall sorts decisions for them: by the open tasks they are on, today.
    fn asker(&self, staffed: &Staffed) -> Result<Asker<'_, ReadStore>, Refusal> {
        let moment = Moment::at(self.store, self.today());
        let mine = self.mine(staffed);
        Ok(Asker::of(moment, mine, &Projects::of(self.build)?))
    }

    /// The open tasks the caller is on.
    fn mine<'s>(&self, staffed: &'s Staffed) -> impl Iterator<Item = &'s Task> {
        let me = staffed.directory.member(self.session);
        staffed.tasks.iter().filter(move |task| {
            task.open() && me.is_some_and(|me| task.members.contains_key(me))
        })
    }

    /// Where the older answers of the projects of the caller's open tasks stand, a line for each that began before its
    /// record.
    fn older(&self, staffed: &Staffed) -> Result<String, Refusal> {
        let repos = self.mine(staffed).flat_map(|task| &task.repos);
        let older = Projects::of(self.build)?.older(repos, self.build)?;
        Ok(older.iter().map(|one| format!("{one}\n")).collect())
    }

    /// Refused when `what` stays with the members of `task`, and the caller is none.
    fn shown(&self, what: &str, task: &TaskId) -> Result<(), Refusal> {
        match self.hidden([task.as_str()])?.is_empty() {
            true => Ok(()),
            false => Err(Refusal::new(format!(
                "{what} stays with the members of {task}"
            ))),
        }
    }

    /// Those of `tasks` whose texts stay with their members, the caller being none. Only where one of them is such a
    /// task does this read who the members are, which takes every task's log.
    fn hidden<'t>(
        &self,
        tasks: impl IntoIterator<Item = &'t str>,
    ) -> Result<BTreeSet<String>, Refusal> {
        let closed = self.build.closed_tasks()?;
        let mut hidden: BTreeSet<String> = tasks
            .into_iter()
            .filter(|task| closed.named(task).is_some())
            .map(str::to_owned)
            .collect();
        if !hidden.is_empty() {
            let staffed = Staffed::of(self.store, self.build)?;
            hidden.retain(|task| !staffed.shows(task, self.session));
        }
        Ok(hidden)
    }

    /// Today in UTC, against which each end of a decision is held.
    fn today(&self) -> Date {
        Timestamp::from(self.now).utc_day()
    }

    /// Refuses a caller that manages no open task and is no standing manager: `what` belongs to the manager.
    fn managers(&self, what: &str) -> Result<(), Refusal> {
        match Directory::managed_by(self.store, self.session)? {
            true => Ok(()),
            false => Err(Refusal::new(format!("{what} to the {}", called(MANAGER)))),
        }
    }

    /// The units recall searches, in the order ties keep: `docs/decisions.md`, each task's files, each task's
    /// meetings, the company's own texts, then with `mail` the messages, the store's own and then each of `mail` it does
    /// not hold, and each task's review threads. A place that does not read is named in place of its records. A task whose
    /// texts stay with its members gives none to any other caller.
    fn units(
        &self,
        staffed: &Staffed,
        mail: Option<&[Received]>,
    ) -> Result<Searched, Refusal> {
        let folders = self.store.folders()?.into_iter();
        let tasks: Vec<TaskId> = folders
            .filter_map(|folder| folder.parse().ok())
            .filter(|id: &TaskId| staffed.shows(id.as_str(), self.session))
            .collect();
        // A task whose log does not read has none.
        let titles: BTreeMap<&str, &str> = staffed
            .tasks
            .iter()
            .map(|task| (task.id.as_str(), task.title.as_str()))
            .collect();
        let mut searched = Searched::default();
        if self.decisions_md.is_file() {
            let text = fs::read_to_string(&self.decisions_md);
            searched.takes(self.decisions_md.display(), text, |text| {
                Unit::of_decisions_md(&text)
            });
        }
        for (names, task) in [&TASK_FILES[..], &[TaskFile::Meetings]]
            .into_iter()
            .flat_map(|names| tasks.iter().map(move |task| (names, task)))
        {
            for &file in names {
                let title = titles.get(task.as_str()).copied().unwrap_or_default();
                let text = self.store.text(task.as_str(), file);
                searched.takes(format!("{task}/{file}"), text, |text| {
                    Unit::of_file(task, title, file, &text)
                });
            }
        }
        searched.takes(
            "the company's own texts",
            Guide::all(self.build),
            |guides| guides.iter().flat_map(Unit::of_guide).collect(),
        );
        if let Some(mail) = mail {
            let before = searched.units.len();
            let log = self.store.read_log(MESSAGES).map_err(Refusal::from);
            let logged =
                log.and_then(|log| Unit::of_messages(&log).map_err(Refusal::from));
            searched.takes(MESSAGES, logged, |logged| logged);
            let held: HashSet<String> = searched.units[before..]
                .iter()
                .map(|unit| unit.file.clone())
                .collect();
            searched.units.extend(
                mail.iter()
                    .flat_map(|received| {
                        let envelope = &received.message.envelope;
                        Unit::of_message(Relay {
                            id: &envelope.id.to_string(),
                            sender: &envelope.sender.to_string(),
                            name: &envelope.name.to_string(),
                            address: &envelope.address,
                            text: &received.message.text,
                        })
                    })
                    .filter(|unit| !held.contains(&unit.file)),
            );
            for task in &tasks {
                self.threads(task, &mut searched);
            }
        }
        Ok(searched)
    }

    /// Adds the review threads of `task` to `searched`, in the order of their names.
    fn threads(&self, task: &TaskId, searched: &mut Searched) {
        let place = format!("{task}/threads");
        let entries = fs::read_dir(self.store.root().join(&place)).if_there();
        let names = entries.and_then(|entries| {
            let names = entries
                .into_iter()
                .flatten()
                .map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()));
            names.collect::<io::Result<Vec<String>>>()
        });
        let mut names = match names {
            Ok(names) => names,
            Err(error) => return searched.misses(place, error),
        };
        names.retain(|name| name.ends_with(".md"));
        names.sort();
        for name in names {
            let at = format!("{place}/{name}");
            let text = self.store.text_at(&at);
            searched.takes(at, text, |text| Unit::of_thread(task, &name, &text));
        }
    }

    /// The `limit` best of the records the caller may read, with `mail` its messages among them, and where older answers
    /// stand when none of the owner's words is among them.
    fn recalled(
        &self,
        recall: &Recall,
        mail: Option<&[Received]>,
        limit: usize,
    ) -> Result<Recalled, Refusal> {
        let staffed = Staffed::of(self.store, self.build)?;
        let Searched { units, unread } = self.units(&staffed, mail)?;
        let ledger =
            Ledger::of(self.store)?.shown(|task| staffed.shows(task, self.session));
        let hits = recall.search(&ledger, &units, &self.asker(&staffed)?, limit);
        let older = match hits.unanswered() {
            true => self.older(&staffed)?,
            false => String::new(),
        };
        Ok(Recalled {
            hits,
            unread,
            older,
        })
    }
}

/// What recall searches.
#[derive(Default)]
struct Searched {
    units: Vec<Unit>,
    /// A line for each place that does not read, with why.
    unread: Vec<String>,
}

impl Searched {
    /// Adds the units `of` what was `read` at `place`; where it does not read, the place and why.
    fn takes<T>(
        &mut self,
        place: impl fmt::Display,
        read: Result<T, impl fmt::Display>,
        of: impl FnOnce(T) -> Vec<Unit>,
    ) {
        match read {
            Ok(read) => self.units.extend(of(read)),
            Err(error) => self.misses(place, error),
        }
    }

    fn misses(&mut self, place: impl fmt::Display, why: impl fmt::Display) {
        self.unread.push(format!("not searched: {place}: {why}\n"));
    }
}

/// What a search found.
struct Recalled {
    hits: Hits,
    /// A line for each place that did not read.
    unread: Vec<String>,
    /// Where older answers stand.
    older: String,
}

impl RecallArgs {
    /// The `limit` best records, four of five with the owner's words on them, and the nearest places in the company's own
    /// texts; with `all`, the caller's mail too, every message to or from it that `daemon` holds. Then a line for each live
    /// note that fits, and whom to ask where none of it answers. Where the terms are ids of notes, those notes alone, whole.
    pub fn run(
        self,
        office: &Office<'_>,
        daemon: &dyn Daemon,
    ) -> Result<String, Refusal> {
        let vectors = office.home.cache(known::VECTORS);
        let model = Model::of(office.build)?;
        let files = SearchFiles::of(model, office.home, &vectors);
        let known = Known::of(office.store, office.session, files)?;
        if self.topics {
            return Ok(known.topics());
        }
        let recall = Recall::new(self.terms.iter().map(String::as_str))?;
        let question = self.terms.join(" ");
        if !self.all && known.asks_notes(&question) {
            return Ok(known.answer(&question, self.repo.as_ref()).text);
        }
        let every = InboxAsk {
            all: true,
            after: None,
        };
        let mail = self
            .all
            .then(|| ask::<InboxRoute>(daemon, &every, ANSWER))
            .transpose()?;
        // The notes' model starts as long as all records take: neither waits for the other.
        let (hits, notes) = thread::scope(|scope| {
            let notes = scope.spawn(|| known.answer(&question, self.repo.as_ref()));
            let hits = office.recalled(&recall, mail.as_deref(), self.limit);
            (hits, notes.joined())
        });
        let Recalled {
            hits,
            unread,
            older,
        } = hits?;
        let found = match notes.fits && hits.found_nothing() {
            true => String::new(),
            false => hits.to_string(),
        };
        let mut printed = found + &unread.concat() + &older;
        if self.all && hits.is_empty() {
            printed.push_str(OWN_MAIL_ONLY);
        }
        if !printed.is_empty() && !notes.text.is_empty() {
            printed.push('\n');
        }
        printed.push_str(&notes.text);
        if hits.asks() {
            printed.push_str(match unread.is_empty() {
                true => NONE_FITS,
                false => NOT_ALL_SEARCHED,
            });
        }
        Ok(printed)
    }
}

/// `co needs --json`: the owner's list, null when the daemon did not give it, then the board's sections.
#[derive(Serialize)]
struct Pane<B> {
    waits: Option<Vec<Item>>,
    #[serde(flatten)]
    board: B,
}

/// `needs.read`: what waits on the owner now, as `co needs` prints it.
pub struct NeedsRoute;

impl Route for NeedsRoute {
    const NAME: &'static str = "needs.read";
    type Ask = NeedsForm;
    type Answer = String;
    const WRITES: bool = false;
}

/// Which form of `co needs` to print.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NeedsForm {
    /// The JSON document of the board's pane.
    Json,
    /// The text for a chat.
    Text,
}

/// What `co needs` prints, from what the daemon keeps: it asks GitHub nothing.
pub struct KeptNeeds {
    /// What GitHub last told.
    pub waiting: Arc<Waiting>,
    /// The company's store.
    pub store: Arc<ReadStore>,
    /// The build, which names the tasks that stay with their members.
    pub build: Build,
    /// The settings, which tell the reviews that a request needs.
    pub settings: Settings,
}

impl KeptNeeds {
    /// It for the member with the id `reader`, `waits` being the owner's list, as JSON for the pane or as text. Without a
    /// member no task that stays with its members shows a text.
    pub fn told(
        &self,
        reader: Option<&str>,
        waits: Option<Vec<Item>>,
        form: NeedsForm,
    ) -> Result<String, Refusal> {
        let staffed = Staffed::of(&self.store, &self.build)?;
        let session = reader.map(|id| Session {
            id: id.to_owned(),
            claude: None,
        });
        let shows = |task: &str| match &session {
            Some(session) => staffed.shows(task, session),
            None => staffed.closed.named(task).is_none(),
        };
        let needs = self
            .waiting
            .needs(&self.store, &self.settings.now().config)?
            .shown(shows);
        if form == NeedsForm::Text {
            return Ok(format!("{}{}", Listed(waits.as_deref()), needs.text()));
        }
        let pane = Pane {
            waits,
            board: needs.board(),
        };
        let written = StoreJson { ascii: false }.write(&pane);
        let written = written.map_err(|error| {
            Refusal::new(format!("the open items are no JSON: {error}"))
        })?;
        Ok(format!("{written}\n"))
    }
}

/// Answers [`NeedsRoute`]; one who is no member gets no list of the owner's.
pub struct TellsNeeds {
    /// What is told.
    pub kept: KeptNeeds,
    /// The messages, which hold the owner's list.
    pub room: Arc<Room>,
    /// Names the member who asks.
    pub identify: Arc<dyn Identify>,
}

impl Handler for TellsNeeds {
    fn routes(&self) -> &'static [&'static str] {
        &[NeedsRoute::NAME]
    }

    fn handle(&self, caller: &Caller, _: &str, ask: &RawValue) -> Reply<Box<RawValue>> {
        NeedsRoute::reply(ask, |form| {
            let reader = self.identify.asking(caller).ok();
            let waits = reader
                .as_ref()
                .map(|_| self.room.read(|mailroom| mailroom.items().collect()));
            let member = reader.as_ref().map(|reader| reader.member.as_str());
            self.kept.told(member, waits, form)
        })
    }
}

impl NeedsArgs {
    /// What waits on the owner now, as JSON for the pane or as text for a chat, as `daemon` keeps it.
    pub fn run(self, daemon: &dyn Daemon) -> Result<String, Refusal> {
        let form = if self.json {
            NeedsForm::Json
        } else {
            NeedsForm::Text
        };
        Ok(ask::<NeedsRoute>(daemon, &form, ANSWER)?)
    }
}
