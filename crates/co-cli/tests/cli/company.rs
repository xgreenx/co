//! The task actions as `co` takes them on its command line: what each prints, writes and refuses, and which of them
//! wait on the caller's queue.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs::{self, Permissions};
use std::io::Read as _;
use std::iter;
use std::os::unix::fs::{PermissionsExt as _, symlink};
use std::path::PathBuf;
use std::process::{Child, Command, ExitCode, Stdio};
use std::sync::{Arc, Mutex};

use clap::Parser;
use co_cli::cmd::company::{CompanyArgs, VerdictReads};
use co_cli::cmd::daemon::Daemon;
use co_cli::cmd::daemon::untaken::LeftFree;
use co_cli::cmd::offer::LiveOffers;
use co_cli::{Command as _, Context};
use co_core::Home;
use co_core::company::{CHECKOUT, OWNER};
use co_core::daemon::{Request, Route as _};
use co_core::{
    At, Blocker, Body, Build, Env, Pid, PieceNamed, PrLinked, PrRow, PrSettled, PrState, PullRequestRef, Refusal,
    SessionRecord, SystemClock, TaskId, WATCHER,
};
use co_fixtures::github::FakeGitHub;
use co_fixtures::member_name;
use co_fixtures::name;
use co_fixtures::store::git;
use co_fixtures::tasks::{HEAD, REPO, TaskFolder, URL, commit_id, linked, pull, session};
use co_fixtures::transcript::StopMark;
use co_github::{Carry, Known};
use co_messages::envelope::{
    Envelope, Kind, Message, MessageId, Outgoing, ReadRoute, Received, Recipient, SendRoute, Sender, SentTo, ShowRoute,
    StandsRoute,
};
use co_messages::files::Picked;
use co_messages::members::KeptStaff;
use co_messages::messages::mailroom::{History, Mailroom};
use co_messages::messages::record::Wake;
use co_messages::messages::room::Room;
use co_messages::msg::answer_files::NoteFilesRoute;
use co_messages::msg::decisions::{DecisionsAsk, DecisionsRoute};
use co_messages::msg::taken::{Marked, TakenRoute};
use co_messages::question::{self, AskRoute, Asking, Placed};
use co_messages::queue::{Item, QueueCheck, Resolve, ResolveRoute, Resolved, ReviewAsk, Stop};
use co_messages::word::AnswerRoomRoute;
use co_review::at_rest::{GivenRest, RestRoute};
use co_review::news::{GivenNews, NewsRoute};
use co_review::next_piece::{GivenPiece, PieceAsk, PieceRoute};
use co_store::log::LogRow as _;
use co_store::raised::TaskQuestions;
use co_store::roster::{Change, FOLDER};
use co_store::store::{Store, StoreError, Writer};
use co_store::task::{LoadError, NoCarry, Step, TaskFile, Tasks};
use co_watch::calls::HearRoute;
use co_watch::duty::{Duty, Tell};
use co_watch::event::ApprovedRoute;
use co_watch::resolved::{Resolved as OpenRows, ResolvedTold};
use jiff::{SignedDuration, Timestamp};
use serde::Deserialize;
use tempfile::TempDir;

use crate::member::Member;
use crate::ran::{Ran, short_home};
use crate::stand_in::{Answer, StandIn};

/// A plan with one row free for a developer.
const PLAN: &str = concat!(
    "| row | owner | files | points | state |\n|---|---|---|---|---|\n\
| A. the docs | free (developer) | ",
    name!(),
    ": docs/flow.md | 2 | open |\n"
);

/// A plan with one row free for a team lead.
const PLAN_FOR_LEAD: &str = concat!(
    "| row | owner | files | state |\n|---|---|---|---|\n\
| B. the lead's part | free (team-lead) | ",
    name!(),
    ": docs/flow.md | open |\n"
);

/// A questions.md with one question waiting on the owner and one answered.
const QUESTIONS: &str = "# Questions\n\n## Q1 Should the courier pay?\n\
- **Situation**: a new neighbour rings.\n- **Choice**: the courier or the guest.\n- **Example**: one ring.\n\
- **Answer**:\n\n## Q2 Which paper?\n- **Situation**: two papers.\n- **Choice**: one.\n- **Example**: Plain.\n\
- **Answer (OWNER, 2026-12-17)**: Plain.\n";

/// What `co take` prints last, whatever the row.
fn ask_first() -> String {
    format!("Ask whoever the row needs before code; {OWNER}'s questions go through the manager.\n")
}

/// The notices a fake daemon took, in order, until [`Post::inbox`] reads them.
#[derive(Clone, Default)]
struct Post(Arc<Mutex<Vec<Outgoing>>>, Arc<Mutex<Queue>>);

/// The caller's queue as the daemon holds it.
#[derive(Debug, Default)]
struct Queue {
    /// Its open items.
    open: Vec<Item>,
    /// Each resolution the daemon took.
    resolved: Vec<Resolve>,
    /// Each message marked taken.
    taken: Vec<MessageId>,
    /// Each PR whose approve the daemon heard of.
    approved: Vec<PullRequestRef>,
    /// Whether the caller asked for the owner's decisions new to it.
    decided: bool,
    /// Whether a member's file has room.
    roomy: bool,
    /// What the caller left with nobody.
    rest: Option<GivenRest>,
    /// The news of the tasks the caller runs.
    news: Option<GivenNews>,
    /// The open review that the caller hears of.
    review: Option<String>,
}

/// The line of a next piece.
const PIECE: &str = "Your next piece";

/// The daemon's answer that names it.
fn piece() -> GivenPiece {
    GivenPiece {
        task: "T-0001".to_owned(),
        named: PieceNamed {
            member: "local_developer".to_owned(),
            row: "A".to_owned(),
            why: None,
        },
        line: PIECE.to_owned(),
    }
}

/// What a route is asked: a message, a resolution of an ask, the id of a message to show, a task, or when a next piece is asked for.
#[derive(Deserialize)]
#[serde(untagged)]
enum Written {
    Decisions(DecisionsAsk),
    Message(Outgoing),
    Approved(PullRequestRef),
    Resolution(Resolve),
    Shown(MessageId),
    Read(Vec<MessageId>),
    Tasks(Vec<TaskId>),
    Piece(PieceAsk),
    Files(Vec<Picked>),
    Question(Box<Asking>),
}

impl Post {
    /// Takes `resolve`, as the message that carries it.
    fn resolve(&self, resolve: Resolve) -> Resolved {
        let Resolve::Re { to, text, .. } = &resolve else {
            panic!("no answer: {resolve:?}");
        };
        let sent = self.take(Outgoing {
            address: to.clone(),
            text: text.clone(),
            kind: Kind::Notice,
            no_deadline: false,
            merge: None,
        });
        self.1.lock().expect("the queue").resolved.push(resolve);
        Resolved::Sent(sent)
    }

    /// Takes `outgoing`, numbered from `M-0001`, as sent to the member its address names, `dry-` and its key.
    fn take(&self, outgoing: Outgoing) -> SentTo {
        let mut taken = self.0.lock().expect("the notices");
        taken.push(outgoing.clone());
        let recipient = Recipient {
            name: member_name(&outgoing.address.replace("local_", "dry-")),
            session: outgoing.address.parse().expect("a session"),
            rang: true,
            due: None,
            deaf: None,
        };
        SentTo {
            id: format!("M-{:04}", taken.len()).parse::<MessageId>().expect("an id"),
            to: vec![recipient],
            unopened: Vec::new(),
            passed_over: Vec::new(),
            question: None,
            line: None,
        }
    }

    /// The messages sent to `local_<key>` since the last read, each with what it asks, which this read takes.
    fn mail(&self, key: &str) -> Vec<(Kind, String)> {
        let address = format!("local_{key}");
        let mut sent = self.0.lock().expect("the notices");
        let (mine, rest): (Vec<Outgoing>, Vec<Outgoing>) =
            sent.drain(..).partition(|outgoing| outgoing.address == address);
        *sent = rest;
        mine.into_iter()
            .map(|outgoing| (outgoing.kind, outgoing.text))
            .collect()
    }

    /// The texts sent to `local_<key>` since the last read, which this read takes.
    fn inbox(&self, key: &str) -> Vec<String> {
        self.mail(key).into_iter().map(|(_, text)| text).collect()
    }

    /// How many notices wait unread.
    fn waiting(&self) -> usize {
        self.0.lock().expect("the notices").len()
    }
}

/// The daemon's duties that offer the free rows and look after those nobody took, with what each told.
struct Offers {
    duty: OpenRows<LiveOffers>,
    told: ResolvedTold,
    left_free: LeftFree,
    left: <LeftFree as Duty>::Told,
}

impl Offers {
    /// What the next pass tells, each with its member's key or its address.
    fn next(&mut self) -> Vec<(String, String)> {
        let tells = self.duty.pass(&mut self.told, Timestamp::now()).expect("a pass");
        Offers::by_key(tells)
    }

    /// What the rows that nobody took tell at `now`, each with its member's key or its address.
    fn left(&mut self, now: Timestamp) -> Vec<(String, String)> {
        Offers::by_key(self.left_free.pass(&mut self.left, now).expect("a pass"))
    }

    /// `tells`, each with its member's key or its address.
    fn by_key(tells: Vec<Tell>) -> Vec<(String, String)> {
        let key = |address: String| address.strip_prefix("local_").map(str::to_owned).unwrap_or(address);
        tells.into_iter().map(|tell| (key(tell.address), tell.text)).collect()
    }
}

/// Message `id` from the member `sender`, as the daemon shows it to a caller.
fn word(id: MessageId, sender: &str) -> Received {
    Received {
        at: "2026-12-17T16:26:38+00:00".parse().expect("a moment"),
        message: Message {
            envelope: Envelope {
                id,
                sender: Sender::Member(sender.parse().expect("a session")),
                name: member_name("lead-1"),
                to: vec!["local_peer".parse().expect("a session")],
                address: "local_peer".to_owned(),
                kind: Kind::Notice,
                no_deadline: false,
                re: None,
                answer: false,
                meeting: None,
            },
            text: "Finding 1 stays open.".to_owned(),
        },
        labels: vec!["dry-peer".to_owned()],
        moved_from: None,
    }
}

/// co-fixtures' staffed task, and a home short enough for the daemon's socket under it.
struct Case {
    folder: TaskFolder,
    home: TempDir,
    task: String,
}

/// A member's session this test started, ended when dropped.
struct Session(Child);

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Case {
    fn new() -> Case {
        let folder = TaskFolder::open();
        let task = folder.staffed().id;
        let home = short_home();
        Case { folder, home, task }
    }

    /// A daemon at the store's socket that names an empty queue and nothing standing to every caller and takes each
    /// notice, for as long as the test runs.
    fn daemon(&self) -> Post {
        self.post(None, None)
    }

    /// A daemon at the store's socket that answers `msg.stands` with `stands`, refuses each notice with `refusal` when
    /// one is named, else takes it, takes each resolution, and names the queue it holds, empty until a test fills it,
    /// for every other route: the notices it took.
    fn post(&self, stands: Option<&str>, refusal: Option<&str>) -> Post {
        let stand_in = StandIn {
            home: self.home.path(),
            tasks: self.folder.root(),
        };
        let post = Post::default();
        let (taken, stands, refusal) = (post.clone(), stands.map(str::to_owned), refusal.map(str::to_owned));
        let tasks = self.folder.root().to_owned();
        // A notice's ask is the message, a resolution's the resolution and a shown message's its id, a read mark's the
        // ids, the questions' the tasks; every other route asks nothing.
        stand_in.serve(
            move |asked: Request<Option<Written>>| match (asked.route.as_str(), asked.ask, &refusal) {
                (StandsRoute::NAME, _, _) => Answer::of(&stands),
                (SendRoute::NAME, Some(_), Some(refusal)) => Answer::refused(refusal),
                (SendRoute::NAME, Some(Written::Message(outgoing)), None) => Answer::of(&taken.take(outgoing)),
                (ResolveRoute::NAME, Some(Written::Resolution(resolve)), None) => Answer::of(&taken.resolve(resolve)),
                (question::RaisedRoute::NAME, Some(Written::Tasks(asked)), _)
                    if asked.iter().all(|task| tasks.join(task.as_str()).is_dir()) =>
                {
                    Answer::of(&TaskQuestions::default())
                }
                (DecisionsRoute::NAME, Some(Written::Decisions(DecisionsAsk::New)), _) => {
                    taken.1.lock().expect("the queue").decided = true;
                    Answer::of(&None::<String>)
                }
                (HearRoute::NAME, ..) => Answer::of(&taken.1.lock().expect("the queue").review),
                (PieceRoute::NAME, Some(Written::Piece(PieceAsk::Ended)), _) => Answer::of(&Some(piece())),
                (PieceRoute::NAME, Some(Written::Piece(PieceAsk::KeptGoing)), _) => Answer::of(&None::<GivenPiece>),
                (RestRoute::NAME, _, _) => Answer::of(&taken.1.lock().expect("the queue").rest),
                (NewsRoute::NAME, _, _) => Answer::of(&taken.1.lock().expect("the queue").news),
                (AskRoute::NAME, Some(Written::Question(question)), _) if question.what == "Which docs?" => {
                    Answer::of(&Placed {
                        id: "Q-0001".parse().expect("a question"),
                        to: "team-lead".to_owned(),
                        members: Vec::new(),
                        item: None,
                    })
                }
                (NoteFilesRoute::NAME, Some(Written::Files(files)), _) => {
                    match files.iter().any(|file| file.name.to_string() == "hidden.txt") {
                        true => Answer::refused("the page may not show hidden.txt"),
                        false => Answer::of(&()),
                    }
                }
                (AnswerRoomRoute::NAME, _, _) => Answer::of(&taken.1.lock().expect("the queue").roomy),
                (ShowRoute::NAME, Some(Written::Shown(id)), _) => Answer::of(&word(id, "local_team-lead")),
                (ApprovedRoute::NAME, Some(Written::Approved(_)), Some(refusal)) => Answer::refused(refusal),
                (ApprovedRoute::NAME, Some(Written::Approved(pr)), None) => {
                    taken.1.lock().expect("the queue").approved.push(pr);
                    Answer::of(&())
                }
                (TakenRoute::NAME, Some(Written::Shown(id)), _) => {
                    taken.1.lock().expect("the queue").taken.push(id);
                    Answer::of(&Marked {
                        sender: WATCHER.to_owned(),
                        question: None,
                    })
                }
                (ReadRoute::NAME, Some(Written::Read(ids)), _) => {
                    let read = |item: &Item| matches!(item, Item::Unread { id, .. } if ids.contains(id));
                    taken.1.lock().expect("the queue").open.retain(|item| !read(item));
                    Answer::of(&ids)
                }
                _ => Answer::of(&taken.1.lock().expect("the queue").open),
            },
        );
        post
    }

    /// `co <args>` run by the member `local_<key>` on this case's store, `input` on its standard input.
    fn co(&self, key: &str, args: &[&str], input: &str) -> Ran {
        Member {
            home: self.home.path(),
            store: self.folder.root(),
            session: &format!("local_{key}"),
        }
        .co(&format!("claude-{key}"), args, input)
    }

    /// `key` hired onto the staff as `role`, under the session `local_<key>` and the name `key`.
    fn hire(&self, key: &str, role: &str) {
        self.hire_in(key, role, "claude");
    }

    /// `key` hired onto the staff as `role` in `harness`, under the session `local_<key>` and the name `key`.
    fn hire_in(&self, key: &str, role: &str, harness: &str) {
        self.staff(Change::Hired {
            at: "2026-12-17T10:00:00+00:00".parse::<At>().expect("a moment"),
            session: format!("local_{key}"),
            name: key.to_owned(),
            role: role.to_owned(),
            harness: harness.to_owned(),
        });
    }

    /// `change` appended to the staff's log.
    fn staff(&self, change: Change) {
        let line = change.line().expect("a roster line");
        self.folder
            .store()
            .log(FOLDER, "staff", |_| Ok::<_, StoreError>(vec![line]))
            .expect("the staff's log");
    }

    /// `key`'s conversation, ended two minutes ago by a person's stop: Claude Code's record of it and the marker it
    /// writes in the transcript when a turn is cut.
    fn stop(&self, key: &str) {
        let claude = "7d0c1f9e-5b2a-4c3d-8e4f-a1b2c3d4e5f6";
        let record = SessionRecord {
            session_id: Some(claude.to_owned()),
            host_session_id: Some(format!("local_{key}")),
            updated_at: Some(1),
            ..SessionRecord::default()
        };
        let record = serde_json::to_string(&record).expect("a record");
        let sessions = self.home.path().join(".claude/sessions");
        fs::create_dir_all(&sessions).expect("the records' folder");
        fs::write(sessions.join("1.json"), record).expect("a record");
        let mark = StopMark::at(Timestamp::now() - SignedDuration::from_mins(2));
        let projects = self.home.path().join(".claude/projects/-dev");
        fs::create_dir_all(&projects).expect("the transcripts' folder");
        fs::write(projects.join(format!("{claude}.jsonl")), format!("{mark}\n")).expect("a transcript");
    }

    /// A running process with Claude Code's record that it is `key`'s session, which stands as `status`.
    fn session(&self, key: &str, status: &str) -> Session {
        let mut child = Command::new("sh")
            .args(["-c", "echo runs; read _"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("the session starts");
        // On Linux a child just started may still name the program that started it: its first byte says it runs its own.
        let output = child.stdout.as_mut().expect("its output");
        output.read_exact(&mut [0]).expect("its first byte");
        let pid = i32::try_from(child.id()).expect("a pid");
        let record = SessionRecord {
            pid: Some(pid),
            proc_start: Some(Pid(pid).read().expect("its process").start().started),
            host_session_id: Some(format!("local_{key}")),
            status: Some(status.to_owned()),
            ..SessionRecord::default()
        };
        let record = serde_json::to_string(&record).expect("a record");
        let sessions = self.home.path().join(".claude/sessions");
        fs::create_dir_all(&sessions).expect("the records' folder");
        fs::write(sessions.join(format!("{pid}.json")), record).expect("a record");
        Session(child)
    }

    /// `text` written as the task's plan by `key`, built from the plan it holds: what `co plan` printed.
    fn plan_as(&self, key: &str, text: &str) -> Ran {
        let held = self
            .folder
            .store()
            .text(&self.task, TaskFile::Plan)
            .expect("the held plan");
        let base = self.saved("base.md", &held);
        self.co(
            key,
            &["plan", &self.task, "plan.md", "--body-file", "-", "--base-file", &base],
            text,
        )
    }

    /// `text` written as the task's plan by the manager, which must succeed: what it printed.
    fn plan(&self, text: &str) -> String {
        let ran = self.plan_as("manager", text);
        assert_eq!(ran.code, Some(0), "{}", ran.err);
        ran.out
    }

    /// `row` of the task ended by `key` with a page it leaves.
    fn finished(&self, key: &str, row: &str) -> Ran {
        let left = [
            "--result",
            "https://example.org/left",
            "--seen",
            "the page there: it opens",
            "--part",
            "1=done",
        ];
        self.co(key, &[&["finish", &self.task, row][..], &left].concat(), "")
    }

    /// The brief a member of `role` hears with `rows` its rows of plan.md.
    fn brief(&self, role: &str, rows: &str) -> String {
        let folder = self.folder.root().join(&self.task);
        format!(
            "{} Gate dry run: you are its {role}. Intake: {}.\nYour rows of {}:\n{rows}Answer in a line once you have \
             started, or say what blocks it.",
            self.task,
            folder.join("intake.md").display(),
            folder.join("plan.md").display()
        )
    }

    /// Commits the plan to a branch `tasks` of the folder's parent, as a company's store stands: who is at work is read
    /// from what is committed.
    fn commit_plan(&self) {
        let (main, tasks) = (self.folder.suite().root(), self.folder.root());
        if !tasks.join(".git").exists() {
            git(main, &["init", "-q", "-b", "tasks"]);
            fs::write(tasks.join(".git"), "gitdir: ../.git\n").expect("the store's link to its repository");
        }
        git(tasks, &["add", "-A"]);
        git(tasks, &["commit", "-q", "-m", &format!("{}: plan.md", self.task)]);
    }

    /// The daemon's duty over this case's store and home, which has seen the plan as it stands.
    fn offers(&self) -> Offers {
        git(self.folder.root(), &["init", "-q", "-b", "tasks"]);
        let build = Build::compiled();
        let daemon = Daemon::at(&build, Home::at(self.home.path()), Some(self.folder.root().to_owned()));
        let daemon = daemon.expect("a daemon");
        let history = History {
            tasks: "9a8b7c".into(),
            log: Vec::new(),
        };
        let started = "2026-12-17T10:00:00+00:00".parse().expect("a moment");
        let mailroom = Mailroom::start(&self.home.path().join("messages"), &history, started);
        let room = Arc::new(Room::of(mailroom.expect("a mailroom")));
        let kept = Arc::new(KeptStaff::of(Arc::clone(self.folder.shared().reading())));
        let mut offers = Offers {
            duty: daemon.resolved(&room, &kept),
            told: ResolvedTold::default(),
            left_free: daemon.left_free(&room, &kept),
            left: BTreeSet::new(),
        };
        offers.next();
        offers
    }

    /// The offer of row `id`, written `line`, to the members `names`.
    fn offer(&self, id: &str, line: &str, names: &[&str]) -> String {
        let co = self.home.path().join(&*CHECKOUT).join("bin/co");
        let all = match names.len() > 1 {
            true => format!("\n{} hear of it at once, and the first take gets it.", names.join(", ")),
            false => String::new(),
        };
        format!(
            "{task} row {id} is free for a developer: run `{co} take {task} {id}`.\n{line}{all}\n\
             Not for you: `{co} take {task} {id} --not \"<why>\"`.",
            co = co.display(),
            task = self.task
        )
    }

    /// The manager closes the task with `note`: what it printed.
    fn step_done(&self, note: &str) -> String {
        let ran = self.co("manager", &["step", &self.task, "done", "--note", note], "");
        assert_eq!(ran.code, Some(0), "{}", ran.err);
        ran.out
    }

    /// The task's `name` on disk.
    fn path(&self, name: &str) -> PathBuf {
        self.folder.root().join(&self.task).join(name)
    }

    /// The task's `name` as it reads now, empty when there is none.
    fn file(&self, name: &str) -> String {
        fs::read_to_string(self.path(name)).unwrap_or_default()
    }

    /// `text` saved outside the store, as a member saves a copy of the task's file for `--base-file`; its path.
    fn saved(&self, name: &str, text: &str) -> String {
        let path = self.home.path().join(name);
        fs::write(&path, text).expect("a saved file");
        path.display().to_string()
    }
}

/// Breaks: store a note's file without asking for room, and refused notes fill the disk; or take it from anywhere, and a
/// credential goes out; or leave the daemon's judge out, and the page gets what it may not show.
#[test]
fn a_note_s_file_comes_from_the_member_s_folder_and_needs_room() {
    let case = Case::new();
    let post = case.daemon();
    case.hire("dev-9", "developer");
    case.plan("| task | owner | state |\n|---|---|---|\n| A. the oven | free (developer) | open |\n");
    let took = case.co("dev-9", &["take", &case.task, "A"], "");
    assert_eq!(took.code, Some(0), "{}", took.err);
    let own = Home::at(case.home.path()).work().join("dev-9");
    fs::create_dir_all(&own).expect("its folder");
    let picture = own.join("oven.png");
    fs::write(&picture, "\u{89}PNG").expect("a picture");
    let picture = picture.display().to_string();
    let elsewhere = case.saved("oven.png", "a picture");
    let tell = |file: &str| {
        case.co(
            "dev-9",
            &["tell", &case.task, "--body-file", "-", "--file", file],
            "It bakes.",
        )
    };
    let full = tell(&picture);
    assert!(full.err.contains("no room for a file"), "{}", full.err);
    post.1.lock().expect("the queue").roomy = true;
    let outside = tell(&elsewhere);
    assert!(outside.err.contains("a file goes out from there"), "{}", outside.err);
    let notes = || case.folder.store().load(&case.task).expect("the task").notes().count();
    let hidden = own.join("hidden.txt");
    fs::write(&hidden, "what the page never shows").expect("a text");
    let judged = tell(&hidden.display().to_string());
    assert!(
        judged.err.contains("the page may not show hidden.txt"),
        "{}",
        judged.err
    );
    assert_eq!(notes(), 0);
    let told = tell(&picture);
    assert_eq!(told.code, Some(0), "{}", told.err);
    assert_eq!(notes(), 1);
}

/// Breaks: ask for a row as before, and the command is refused; list by the task alone, and the architect reads the
/// developer's row; take the task without a row, and it lists nothing it was asked for.
#[test]
fn a_take_without_a_row_lists_the_rows_the_member_can_take() {
    let case = Case::new();
    let _post = case.daemon();
    case.hire("dev-9", "developer");
    case.hire("arch-9", "architect");
    fs::write(case.path("plan.md"), PLAN).expect("a plan");
    let ran = case.co("dev-9", &["take"], "");
    assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""));
    let line = format!("\n- `co take {} A`: The docs\n", case.task);
    assert!(
        ran.out.starts_with("Free for you") && ran.out.contains(&line),
        "{}",
        ran.out
    );
    let ran = case.co("arch-9", &["take"], "");
    assert_eq!((ran.code, ran.out.as_str()), (Some(0), "No row is free for you now.\n"));
    let ran = case.co("dev-9", &["take", &case.task], "");
    assert_eq!(ran.code, Some(2), "a task needs its row: {}", ran.err);
}

/// Break: print the free rows alone, and nobody hears of a merged pull request to read.
#[test]
fn a_take_without_a_row_names_the_merged_requests_to_read() {
    let case = Case::new();
    let _post = case.daemon();
    case.hire("arch-9", "architect");
    let linked = PrLinked {
        url: pull(URL),
        author: String::new(),
    };
    let merged = PrSettled {
        url: pull(URL),
        state: PrState::Merged,
    };
    // The command reads the clock of the machine, so the merge is as new as that says.
    let store = Store::folder(case.folder.root());
    for body in [Body::from(linked), Body::from(merged)] {
        let writer = Writer {
            session: &session("local_developer"),
            routing: case.folder.routing(),
            carry: &mut NoCarry,
        };
        store
            .append(&case.task, |_| Ok::<_, LoadError>(body), writer, None)
            .expect("the merge");
    }
    let ran = case.co("arch-9", &["take"], "");
    let line = format!(
        "\n- `co pr diff {URL}`, then `co verdict {} {URL} --findings <file> --sha ",
        case.task
    );
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    assert!(
        ran.out.starts_with("No row is free for you now.\nOr read one") && ran.out.contains(&line),
        "{}",
        ran.out
    );
}

/// A member whose last row ends is woken with the rows it can take next. Breaks: send it as a notice, and the member
/// sleeps on; send it to one with a row left, and a member at work is woken.
#[test]
fn a_member_whose_last_row_ends_is_offered_the_free_ones() {
    let case = Case::new();
    let post = case.daemon();
    case.hire("dev-ring", "developer");
    case.plan(
        "| task | owner | points | state |\n|---|---|---|---|\n| C. ring | free (developer) | 1 | open |\n| A. lock | dev-ring \
         | 1 | open |\n| B. bell | dev-ring | 1 | open |\n",
    );
    post.mail("dev-ring");
    let list = format!(
        "Free for you, the one to take first at the top:\n- `co take {} C`: Ring",
        case.task
    );
    let heard = |row: &str| {
        let ran = case.finished("manager", row);
        assert_eq!(ran.code, Some(0), "{}", ran.err);
        let mail = post.mail("dev-ring").into_iter();
        let ended = mail.filter(|(_, text)| text.contains(" done. Did you learn"));
        ended
            .map(|(kind, text)| (kind, text.ends_with(&list)))
            .collect::<Vec<_>>()
    };
    assert_eq!(heard("A"), [(Kind::Notice, false)], "B is left");
    assert_eq!(heard("B"), [(Kind::Offer, true)], "none is left");
}

/// Breaks: leave the learned question to a plan that somebody writes, and a member that ends its row is asked nothing; run
/// a second end as the first; take a message that no log holds as a proof; keep the next piece from the member that ended
/// its row.
#[test]
fn a_finish_ends_the_row_says_what_starts_and_asks_what_the_member_learned() {
    let case = Case::new();
    let post = case.daemon();
    case.hire("dev-9", "developer");
    case.plan(
        "| task | owner | after | points | state |\n|---|---|---|---|---|\n| A. the docs | dev-9 | | 1 | open |\n\
         | B. the page | dry-peer | A | 2 | open |\n",
    );
    post.mail("dev-9");
    let task = &case.task;
    let bare = case.co("dev-9", &["finish", task, "A"], "");
    assert_eq!(bare.code, Some(1));
    assert!(bare.err.contains("nothing shows what row A of"), "{}", bare.err);
    let report = case.saved("report.md", "what was found\n");
    let ran = case.co(
        "dev-9",
        &["finish", task, "A", "--result", &report, "--part", "1=done"],
        "",
    );
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    let said = format!(
        "{task}: row A is done. It leaves {report}.\nThese can start now, and whose they are hears so: {task} B.\n"
    );
    assert!(ran.out.starts_with(&said), "{}", ran.out);
    let plan = case.file("plan.md");
    assert!(plan.contains("| A. the docs | dev-9 | | 1 | done |"), "{plan}");
    assert!(ran.out.contains("Did you learn"), "{}", ran.out);
    assert!(ran.out.ends_with(&format!("{PIECE}\n")), "{}", ran.out);
    let again = case.co(
        "dev-9",
        &["finish", task, "A", "--result", &report, "--part", "1=done"],
        "",
    );
    assert!(
        again.out.starts_with("row A was over already: done, since "),
        "{}",
        again.out
    );
    assert!(!again.out.contains("Did you learn"), "{}", again.out);
    let dropped = case.co("dev-9", &["finish", task, "B", "--drop"], "");
    assert_eq!(dropped.code, Some(2), "a row is given up for a reason: {}", dropped.err);
}

/// Breaks: count another member's runs, those of another row, those that ended before the take, or one that picks tests by
/// name; or leave the queue out, and a row whose tests ended red five times ends without a word. Count a time in which two
/// runs waited twice, or another's waits.
#[test]
fn a_finish_asks_about_the_red_runs_of_its_row_and_counts_what_its_runs_waited() {
    let case = Case::new();
    let _post = case.daemon();
    case.hire("dev-9", "developer");
    case.plan("| task | owner | state |\n|---|---|---|\n| A. the oven | free (developer) | open |\n");
    let task = &case.task;
    let took = case.co("dev-9", &["take", task, "A"], "");
    assert_eq!(took.code, Some(0), "{}", took.err);
    let runs = Home::at(case.home.path()).work().join("runs");
    fs::create_dir_all(&runs).expect("the queue");
    let now = Timestamp::now();
    let red = |id: u64, owner: &str, row: &str, words: &str, added: Timestamp| {
        let words: Vec<String> = words.split(' ').map(|word| format!("{word:?}")).collect();
        let at = |minutes| At::from(added + SignedDuration::from_mins(minutes));
        let (words, started, ended) = (words.join(","), at(4), at(7));
        let entry = format!(
            r#"{{"v":1,"id":{id},"owner":"{owner}","task":"{task}","row":"{row}","clone":"/clone","folder":"",
                "command":[{words}],"lane":"main","alone":false,"added":"{}","started":"{started}","ended":"{ended}",
                "end":{{"failed":101}}}}"#,
            at(0)
        );
        fs::write(runs.join(format!("{id}.json")), entry).expect("a file");
    };
    red(1, "dev-9", "A", "cargo test", now - SignedDuration::from_hours(9));
    for id in 2..=5 {
        red(id, "dev-9", "A", "cargo test", now + SignedDuration::from_mins(1));
    }
    for id in 10..=15 {
        red(id, "dev-9", "A", "cargo test bakes", now + SignedDuration::from_mins(1));
    }
    red(20, "dev-8", "A", "cargo test", now + SignedDuration::from_mins(30));
    red(21, "dev-9", "B", "cargo test", now + SignedDuration::from_mins(30));
    let report = case.saved("report.md", "what was found\n");
    let end = ["finish", task, "A", "--result", &report, "--part", "1=done"];
    red(22, "dev-9", "A", "cargo test", now + SignedDuration::from_mins(3));
    let asked = case.co("dev-9", &end, "");
    assert_eq!(asked.code, Some(1), "{}", asked.out);
    assert!(
        asked.err.contains("\n1. `cargo test` ended red 5 times: 15 min\n"),
        "{}",
        asked.err
    );
    let ended = case.co(
        "dev-9",
        &[&end[..], &["--met", "1=once the disk was full"]].concat(),
        "",
    );
    assert_eq!(ended.code, Some(0), "{}", ended.err);
    let asks = "\nWhat was bad or slow? co gripe \"<one line>\" --lost 40m\n";
    assert!(ended.out.contains(asks), "{}", ended.out);
    let gripes = case.co("dev-9", &["gripes"], "").out;
    assert_eq!(
        gripes,
        "G-0001: waits in the queue of runs\n  named once by co; 6 min lost\n"
    );
}

/// Breaks: have one of them start `git` or `gh`, whose answer the daemon keeps.
#[test]
fn a_command_that_shows_starts_neither_git_nor_gh() {
    let case = Case::new();
    let _post = case.daemon();
    case.hire("dev-9", "developer");
    let programs = TempDir::new().expect("a folder");
    let started = programs.path().join("started");
    for program in ["git", "gh"] {
        let script = format!("#!/bin/sh\necho \"{program} $*\" >> '{}'\nexit 1\n", started.display());
        let file = programs.path().join(program);
        fs::write(&file, script).expect("a program");
        fs::set_permissions(&file, Permissions::from_mode(0o755)).expect("one that runs");
    }
    let real = std::env::var_os("PATH").unwrap_or_default();
    let paths = iter::once(programs.path().to_owned()).chain(std::env::split_paths(&real));
    let path = std::env::join_paths(paths).expect("a path");
    let member = Member {
        home: case.home.path(),
        store: case.folder.root(),
        session: "local_dev-9",
    };
    for line in [
        "decision list TASK",
        "gripes",
        "order",
        "order TASK",
        "order --all",
        "recall which door stands open",
        "run list",
        "task quiet",
        "task show TASK",
    ] {
        let line = line.replace("TASK", &case.task);
        let args: Vec<&str> = line.split(' ').collect();
        let ran = member.co_on(&path, "claude-dev-9", &args, "");
        assert_eq!(ran.code, Some(0), "co {line}: {}", ran.err);
        let started = fs::read_to_string(&started).unwrap_or_default();
        assert_eq!(started, "", "co {line}");
    }
}

/// Break: write the plan before the rows it adds are read, and a typed `waiting` stands where `co` alone says it.
#[test]
fn a_plan_that_types_a_row_s_state_is_refused_with_the_line_as_it_should_read() {
    let case = Case::new();
    let _post = case.daemon();
    let header =
        "| task | owner | after | points | state |\n|---|---|---|---|---|\n| A. the docs | dev-9 | | 1 | open |\n";
    case.plan(header);
    let typed = format!("{header}| B. the page | dev-9 | A | 2 | waiting |\n");

    let ran = case.plan_as("manager", &typed);
    assert_eq!(ran.code, Some(1), "{}", ran.out);
    assert!(
        ran.err.contains("B: `waiting` is `co`'s to say")
            && ran.err.contains("\n  | B. the page | dev-9 | A | 2 | open |"),
        "{}",
        ran.err
    );
    assert!(!case.file("plan.md").contains("B. the page"));
}

/// Break: name the next piece at a finish alone, and a member that let its row go rests with nothing.
#[test]
fn a_member_that_lets_a_row_go_hears_its_next_piece() {
    let case = Case::new();
    let _post = case.daemon();
    case.hire("dev-9", "developer");
    case.plan("| task | owner | state |\n|---|---|---|\n| A. the docs | dev-9 | open |\n");
    let task = &case.task;
    let taken = case.co("dev-9", &["take", task, "A"], "");
    assert_eq!(taken.code, Some(0), "{}", taken.err);
    let row = format!("{task}/A");
    let question = ["leave", &row, "Which docs?", "--why", "There are two.", "--no-clone"];
    let summary = [
        "--done",
        "nothing",
        "--left",
        "all",
        "--tried",
        "nothing",
        "--known",
        "nothing",
        "--changes",
        "which is written",
    ];
    let left = case.co("dev-9", &[&question[..], &summary].concat(), "");
    assert_eq!(left.code, Some(0), "{}", left.err);
    let said = format!("{task} row A is let go; it waits for Q-0001, ");
    assert!(left.out.starts_with(&said), "{}", left.out);
    assert!(left.out.ends_with(&format!("\n{PIECE}\n")), "{}", left.out);
}

/// Breaks: let what a member left with nobody take the place of its next piece, which the turn's second end names to
/// nobody that never had one; name another piece beside a row that the member began.
#[test]
fn a_turn_s_end_names_the_next_piece_behind_a_question_and_not_behind_a_row() {
    let case = Case::new();
    let post = case.daemon();
    case.hire("dev-9", "developer");
    let ends = |rows: BTreeSet<(String, String)>| {
        post.1.lock().expect("the queue").rest = Some(GivenRest {
            member: "local_dev-9".to_owned(),
            unheld: None,
            rows,
            line: "What you left".to_owned(),
        });
        let input = r#"{"hook_event_name": "Stop", "stop_hook_active": false}"#;
        let ran = case.co("dev-9", &["hook", "stop"], input);
        assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""));
        ran.out
    };
    let both = ends(BTreeSet::new());
    assert!(both.contains(&format!("What you left\\n\\n{PIECE}")), "{both}");
    let row = ends(BTreeSet::from([(case.task.clone(), "A".to_owned())]));
    assert!(row.contains("What you left") && !row.contains(PIECE), "{row}");
}

/// Break: ask as one whose turn ended by itself, and a member that takes nothing goes on without end.
#[test]
fn a_turn_that_a_next_piece_kept_going_ends() {
    let case = Case::new();
    let _post = case.daemon();
    case.hire("dev-9", "developer");
    let named = |kept_going: bool| {
        let input = format!(r#"{{"hook_event_name": "Stop", "stop_hook_active": {kept_going}}}"#);
        let ran = case.co("dev-9", &["hook", "stop"], &input);
        assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""));
        ran.out.contains(PIECE)
    };
    assert_eq!((named(false), named(true)), (true, false));
}

/// Break: name a piece of the member's own in front of it, and somebody else's request goes on waiting.
#[test]
fn a_turn_s_end_names_an_open_review_before_a_piece() {
    let case = Case::new();
    let post = case.daemon();
    case.hire("dev-9", "developer");
    let review = "A request waits for a review";
    post.1.lock().expect("the queue").review = Some(review.to_owned());
    let input = r#"{"hook_event_name": "Stop", "stop_hook_active": false}"#;
    let ran = case.co("dev-9", &["hook", "stop"], input);
    assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""));
    assert!(ran.out.contains(review) && !ran.out.contains(PIECE), "{}", ran.out);
}

/// Break: leave the news out of the turn's end, and the lead ends it without telling the owner.
#[test]
fn a_turn_s_end_names_the_news_of_the_tasks_its_member_runs() {
    let case = Case::new();
    let post = case.daemon();
    case.hire("team-lead", "team-lead");
    post.1.lock().expect("the queue").news = Some(GivenNews {
        member: "local_team-lead".to_owned(),
        tasks: vec![case.task.clone()],
        line: "News of the tasks you run".to_owned(),
    });
    let input = r#"{"hook_event_name": "Stop", "stop_hook_active": false}"#;
    let ran = case.co("team-lead", &["hook", "stop"], input);
    assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""));
    assert!(
        ran.out.contains(&format!("{PIECE}\\n\\nNews of the tasks you run")),
        "{}",
        ran.out
    );
}

/// Break: hand over a row without the steps in which it is built.
#[test]
fn a_take_prints_the_steps_of_its_row() {
    let case = Case::new();
    let _post = case.daemon();
    case.hire("dev-9", "developer");
    fs::write(case.path("plan.md"), PLAN).expect("a plan");
    let steps = r#"{"at":"2026-12-17T11:00:00+00:00","session":"local_a","row":"A","kind":"written","steps":["draft","merged: it"]}"#;
    fs::write(case.path("steps.jsonl"), format!("{steps}\n")).expect("steps");
    let ran = case.co("dev-9", &["take", &case.task, "A"], "");
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    let told = format!(
        "\n{}/A: 0 of 2 steps done\n1. open: draft\n2. open: merged: it\n",
        case.task
    );
    assert!(ran.out.contains(&told), "{}", ran.out);
}

/// Breaks: print nothing on a take, and the taker reads neither its row nor who agrees the route; write no name in the
/// owner cell, and the row stays free; print no open question, and the taker codes past what waits on the owner; ask for
/// no decision, and it codes past what holds for the row; tell
/// nobody, and the team lead does not learn who took the row; hold the take on an ask its taker has not answered, and
/// the free row waits; let an unread message past too, and the taker goes on without reading what may stop it.
#[test]
fn a_take_names_its_taker_in_the_row_prints_what_to_read_before_code_and_tells_the_lead() {
    let case = Case::new();
    let post = case.daemon();
    case.hire("dev-9", "developer");
    fs::write(case.path("plan.md"), PLAN).expect("a plan");
    fs::write(case.path("questions.md"), QUESTIONS.replace("OWNER", &OWNER)).expect("questions");
    let unread = Item::Unread {
        id: "M-0012".parse::<MessageId>().expect("an id"),
        from: member_name("manager"),
        at: "2026-12-17T11:00:00+00:00".parse::<At>().expect("a moment"),
        wake: Wake::Now,
        quiet: false,
        landed: None,
    };
    post.1.lock().expect("the queue").open = vec![unread, review_ask("M-0011", "manager", URL)];
    let held = case.co("dev-9", &["take", &case.task, "A"], "");
    assert_eq!(
        (held.code, held.err.as_str()),
        (
            Some(1),
            "co: you had 1 unread message(s), printed with this refusal and now read: act on them, then run this again\n\
             - M-0012 from manager at 2026-12-17T11:00:00+00:00: co msg show M-0012 prints it again\n"
        )
    );
    assert!(held.out.ends_with("\nFinding 1 stays open.\n"), "{}", held.out);
    assert_eq!(case.file("plan.md"), PLAN);
    let ran = case.co("dev-9", &["take", &case.task, "A"], "");
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    let taken = concat!(
        "| A. the docs | dev-9 (took; was free (developer)) | ",
        name!(),
        ": docs/flow.md | 2 | open |"
    );
    let opening = format!(
        "{}: you took row A, working in {REPO}.\n{taken}\nAgrees the route: security-auditor (dry-security-auditor)\n",
        case.task
    );
    let ask = ask_first();
    let closing = format!(
        "Open question: Q1 Should the courier pay?\n{ask}\
         {0}/A has no steps yet. Write how it is built: `co plan steps {0}/A --body-file -`, a line each. `co` marks \
         those that begin with `request:`, `merged:` or `live:` itself.\n\
         You have 45 min to finish this task. Choose the way of work that delivers the task in time or earlier, with best \
         performance and perfect or almost perfect quality.\n\
         sent M-0001 to local_team-lead: dry-team-lead; rang the session of dry-team-lead\n",
        case.task
    );
    assert!(ran.out.starts_with(&opening), "{}", ran.out);
    assert!(ran.out.ends_with(&closing), "{}", ran.out);
    let between = &ran.out[opening.len()..ran.out.len() - closing.len()];
    assert!(between.lines().all(|line| line.starts_with("Reviews: ")), "{between}");
    assert!(case.file("plan.md").contains(taken));
    assert_eq!(post.inbox("team-lead"), [format!("{}: dev-9 took row A.", case.task)]);
    assert_eq!(post.waiting(), 0, "only the team lead hears");
    assert!(
        post.1.lock().expect("the queue").decided,
        "it asks for the row's decisions"
    );
    assert!(
        post.1.lock().expect("the queue").resolved.is_empty(),
        "the ask stays open"
    );
}

/// `co take` reads every word after the task as the row's name, so a row whose first word others share is taken by its
/// label's first words. Break: take only the first word, and the take refuses as two rows named 'alert'.
#[test]
fn a_take_reads_the_row_s_name_from_every_word_after_the_task() {
    let case = Case::new();
    case.daemon();
    case.hire("dev-9", "developer");
    let plan = concat!(
        "| row | owner | files | state |\n|---|---|---|---|\n| **alert: the fee page** | free (developer) | ",
        name!(),
        ": fee.md | open |\n| **alert: the fee route** | free (developer) | ",
        name!(),
        ": route.md | open |\n"
    );
    fs::write(case.path("plan.md"), plan).expect("a plan");
    let ran = case.co("dev-9", &["take", &case.task, "alert:", "the", "fee", "route"], "");
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    assert!(
        case.file("plan.md").contains(concat!(
            "| **alert: the fee route** | dev-9 (took; was free (developer)) | ",
            name!(),
            ": route.md | open |"
        )),
        "{}",
        case.file("plan.md")
    );
}

/// Break: tell a lead that left the staff, whose session takes no message, and nobody hears who took the row.
#[test]
fn a_take_on_a_task_whose_team_lead_left_the_staff_tells_the_manager() {
    let case = Case::new();
    let post = case.daemon();
    case.hire("dev-9", "developer");
    case.hire("team-lead", "team-lead");
    case.staff(Change::Fired {
        at: "2026-12-17T11:00:00+00:00".parse::<At>().expect("a moment"),
        name: "team-lead".to_owned(),
    });
    fs::write(case.path("plan.md"), PLAN).expect("a plan");
    let ran = case.co("dev-9", &["take", &case.task, "A"], "");
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    assert_eq!(post.inbox("manager"), [format!("{}: dev-9 took row A.", case.task)]);
    assert_eq!(post.waiting(), 0, "only the manager hears");
}

/// Break: tell every team lead, the taker too, and a lead that took its own row hears of it while the manager does not.
#[test]
fn a_team_lead_taking_a_row_tells_the_manager() {
    let case = Case::new();
    let post = case.daemon();
    case.hire("team-lead", "team-lead");
    fs::write(case.path("plan.md"), PLAN_FOR_LEAD).expect("a plan");
    let ran = case.co("team-lead", &["take", &case.task, "B"], "");
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    assert!(
        ran.out
            .ends_with("sent M-0001 to local_manager: dry-manager; rang the session of dry-manager\n"),
        "{}",
        ran.out
    );
    assert_eq!(
        post.inbox("manager"),
        [format!("{}: team-lead took row B.", case.task)],
        "the staff's name"
    );
    assert_eq!(post.waiting(), 0);
}

/// Break: let a forward step through when no daemon answers, and the row is taken with the taker's queue unread.
#[test]
fn a_forward_step_whose_queue_no_daemon_names_is_refused_unwritten() {
    let case = Case::new();
    case.hire("dev-9", "developer");
    fs::write(case.path("plan.md"), PLAN).expect("a plan");
    let ran = case.co("dev-9", &["take", &case.task, "A"], "");
    assert_eq!(ran.code, Some(1));
    assert_eq!(ran.err, "co: cannot read your queue: co daemon not answering\n");
    assert_eq!(case.file("plan.md"), PLAN);
}

/// Break: drop the check of what stands, and a member a person stopped takes a row.
#[test]
fn a_stopped_member_takes_no_row() {
    let case = Case::new();
    case.post(Some("A person stopped you."), None);
    case.hire("dev-9", "developer");
    fs::write(case.path("plan.md"), PLAN).expect("a plan");
    let ran = case.co("dev-9", &["take", &case.task, "A"], "");
    assert_eq!(ran.code, Some(1));
    assert_eq!(ran.err, "co: a stopped member takes no row: A person stopped you.\n");
    assert_eq!(case.file("plan.md"), PLAN);
}

/// A closed task takes `co memory learned` from a member its close left owing, with no queue asked, and prints what was
/// recorded. Break: refuse it on a closed task, or ask the queue first, and the member can never clear its item.
#[test]
fn a_closed_task_takes_what_a_member_learned() {
    let case = Case::new();
    case.daemon();
    case.step_done("finished: PR 9 merged");
    let ran = case.co("manager", &["memory", "learned", &case.task, "nothing"], "");
    assert_eq!(
        (ran.code, ran.out),
        (Some(0), format!("{}: learned nothing\n", case.task)),
        "{}",
        ran.err
    );
    let ran = case.co("manager", &["memory", "learned", &case.task, "none"], "");
    assert!(
        ran.err.contains("neither a note's id, as N-0001, nor `nothing`"),
        "{}",
        ran.err
    );
}

/// Breaks: say it of a task without features, or read the open row a close leaves as one that builds.
#[test]
fn a_feature_without_a_row_is_told_to_the_plans_writer_and_at_the_close() {
    let case = Case::new();
    case.daemon();
    let plan = |feature: &str| {
        format!(
            "| task | owner | after | points | feature | state |\n|---|---|---|---|---|---|\n\
             | Room | free (developer) | any | 1 | {feature} | open |\n"
        )
    };
    let silent = "rows Room say nothing of a feature";
    assert!(!case.plan(&plan("")).contains(silent));
    let spec = "## Chat\n\n| name | feature | state |\n|---|---|---|\n| Talk | A task has a chat. |  |\n";
    fs::write(case.path("spec.md"), spec).expect("the features");
    assert!(!case.plan(&plan("Talk")).contains(silent));
    let printed = case.plan(&plan(""));
    assert!(printed.contains(silent), "{printed}");
    case.plan(&plan("Talk"));

    let closed = case.step_done("stopped: a trial");

    let left = format!("{0} is closed with features that no row built: {0}/Talk.", case.task);
    assert!(closed.contains(&left), "{closed}");
}

/// A plan whose row A the developer owns.
const OWNED: &str = "| task | owner | files it owns | state |\n|---|---|---|---|\n\
| A. `next_owners` | dry-developer | `build/co/task.py` | open |\n";

/// As [`OWNED`], with the points of each row.
const POINTED: &str = "| task | owner | files it owns | points | state |\n|---|---|---|---|---|\n\
| A. `next_owners` | dry-developer | `build/co/task.py` | 5 | open |\n";

/// Row A of [`OWNED`].
const ROW_A: &str = "| A. `next_owners` | dry-developer | `build/co/task.py` | open |";

/// test_a_plan_edit_briefs_only_the_members_its_changed_rows_name. Breaks: drop the briefs from `co plan`, and the
/// developer never hears of its row; brief each member a row names rather than a changed row, and the developer hears
/// again; send the brief as a notice, and a new owner owes no answer.
#[test]
fn a_plan_edit_briefs_only_the_members_its_changed_rows_name() {
    let case = Case::new();
    let post = case.daemon();
    let out = case.plan(OWNED);
    assert!(out.contains("sent M-0001 to local_developer: dry-developer"), "{out}");
    assert_eq!(
        post.mail("developer"),
        [(Kind::Ask, case.brief("developer", &format!("{ROW_A}\n")))]
    );
    case.hire("dev-ring", "developer");
    let row = "| C. watcher | dry-peer | `build/co/turnwatch.py` | open |";
    let out = case.plan(&format!(
        "{OWNED}{row}\n| D. ring | dev-ring | `build/co/cli.py` | open |\n"
    ));
    let unreached = format!("{}: D names dev-ring, who is not on the task", case.task);
    assert!(out.contains(&unreached), "{out}");
    assert!(out.contains("to local_peer: dry-peer"), "{out}");
    assert_eq!(
        post.mail("peer"),
        [(Kind::Ask, case.brief("developer", &format!("{row}\n")))]
    );
    assert_eq!(
        post.waiting(),
        0,
        "the developer's row did not change, and the writer briefs nobody"
    );
}

/// test_a_note_added_to_a_row_tells_its_owner_and_sends_no_brief and test_the_writer_of_the_plan_is_not_briefed_on_its
/// _own_rows. Breaks: brief on every changed row, and a note re-briefs the developer; leave the writer in, and the team
/// lead hears of its own row.
#[test]
fn a_note_tells_the_rows_owner_they_changed_and_the_writer_hears_nothing() {
    let case = Case::new();
    let post = case.daemon();
    case.plan(OWNED);
    post.mail("developer");
    let noted = "| A. `next_owners` (the wake keeps its order) | dry-developer | `build/co/task.py` | open |";
    case.plan(&OWNED.replace(ROW_A, noted));
    let plan = case.folder.root().join(&case.task).join("plan.md");
    let label = "A, task: A. `next_owners` (the wake keeps its order)";
    let changed = format!("{}: your rows of {} changed:\n{label}\n", case.task, plan.display());
    assert_eq!(post.mail("developer"), [(Kind::Notice, changed)]);
    let own = "| D. replay | dry-team-lead | `build/tests/test_turnwatch_replay.py` | open |";
    let ran = case.plan_as("team-lead", &format!("{}{own}\n", OWNED.replace(ROW_A, noted)));
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    assert_eq!(post.waiting(), 0, "{}", ran.out);
}

/// Breaks: tell a row whole, and a column added to the plan sends each member every word of its rows again; tell of
/// closed rows too, and it sends all it ever closed; tell of open rows alone, and nobody hears that its row was dropped.
#[test]
fn a_changed_row_tells_its_owner_the_changed_cells_and_nothing_once_closed() {
    let case = Case::new();
    let post = case.daemon();
    let plan = case.folder.root().join(&case.task).join("plan.md");
    let told = |cell: &str| {
        let text = format!("{}: your rows of {} changed:\n{cell}\n", case.task, plan.display());
        [(Kind::Notice, text)]
    };
    case.plan(OWNED);
    post.mail("developer");
    case.plan(&POINTED.replace("| 5 |", "|  |"));
    assert_eq!(post.waiting(), 0, "an empty column says nothing");
    case.plan(POINTED);
    assert_eq!(post.mail("developer"), told("A, points: 5"));
    case.plan(&POINTED.replace("| 5 | open |", "|  | dropped |"));
    assert_eq!(post.mail("developer"), told("A, points: (empty)\nA, state: dropped"));
    case.plan(&POINTED.replace("open", "dropped"));
    assert_eq!(post.waiting(), 0, "the row was closed before its points came back");
}

/// Breaks: drop the ask from `co finish`, and nobody hears that its row is done; send the writer's to its inbox, and it
/// reads its own write as a message.
#[test]
fn a_row_the_lead_ends_asks_its_owner_and_prints_the_leads_own() {
    let case = Case::new();
    let post = case.daemon();
    case.hire("dev-ring", "developer");
    case.hire("team-lead", "team-lead");
    let plan = "| task | owner | state |\n|---|---|---|\n| A. lock | dev-ring | open |\n| B. lead's part | team-lead | \
                open |\n";
    case.plan_as("team-lead", plan);
    post.mail("dev-ring");
    let typed = case.plan_as("team-lead", &plan.replace("dev-ring | open", "dev-ring | done"));
    assert_eq!(typed.code, Some(1), "{}", typed.out);
    let command = format!("`co finish {} A`", case.task);
    assert!(typed.err.contains(&command), "{}", typed.err);
    let [other, ran] = ["A", "B"].map(|row| case.finished("team-lead", row));
    assert_eq!((other.code, ran.code), (Some(0), Some(0)), "{} {}", other.err, ran.err);
    let own = format!("{} row B done. Did you learn", case.task);
    assert!(ran.out.lines().any(|line| line.starts_with(&own)), "{}", ran.out);
    let mail = post.mail("dev-ring");
    let asked = format!("{} row A done. Did you learn", case.task);
    let asks = mail
        .iter()
        .filter(|(kind, text)| *kind == Kind::Notice && text.starts_with(&asked));
    assert_eq!(asks.count(), 1, "{mail:?}");
    assert_eq!(post.waiting(), 0, "{}", ran.out);
    let last = format!("{}: dev-ring owns no open row. Free rows that fit: none.", case.task);
    let said: Vec<&str> = other
        .out
        .lines()
        .chain(ran.out.lines())
        .filter(|line| line.contains(" owns no open row"))
        .collect();
    assert_eq!(said, [last], "the lead who writes reads of dev-ring, and not of itself");
}

/// Breaks: offer it to one of them, and dev-two waits; offer it to an architect or a member of another harness; or offer it
/// at each pass.
#[test]
fn a_free_row_is_offered_by_the_daemon_alone_to_each_idle_developer_at_once() {
    let case = Case::new();
    let post = case.daemon();
    case.hire("dev-ring", "developer");
    case.hire("dev-two", "developer");
    case.hire("arch-ring", "architect");
    case.hire_in("neon-ring", "developer", "kimi");
    case.hire("manager", "manager");
    let mut offers = case.offers();
    let row = "| C. ring | free (developer) | `build/co/cli.py` | 5 | open |";
    case.plan(&format!("{POINTED}{row}\n"));
    for key in ["dev-ring", "dev-two"] {
        assert_eq!(post.inbox(key), Vec::<String>::new(), "the command offers nothing");
    }
    let offer = case.offer("C", row, &["dev-ring", "dev-two"]);
    let both = ["dev-ring", "dev-two"].map(|key| (key.to_owned(), offer.clone()));
    assert_eq!(offers.next(), both);
    assert_eq!(offers.next(), []);
}

/// Break: name the same member first in each, and two members go for one row while the other lies free.
#[test]
fn two_rows_that_come_free_at_once_name_two_members_first() {
    let case = Case::new();
    case.daemon();
    for key in ["dev-a", "dev-b"] {
        case.hire(key, "developer");
    }
    let mut offers = case.offers();
    let rows = ["C", "D"].map(|id| format!("| {id}. ring | free (developer) | `build/co/{id}.py` | 5 | open |"));
    case.plan(&format!("{POINTED}{}\n", rows.join("\n")));
    let c = case.offer("C", &rows[0], &["dev-a", "dev-b"]);
    let d = case.offer("D", &rows[1], &["dev-b", "dev-a"]);
    let told = [("dev-a", &c), ("dev-b", &c), ("dev-b", &d), ("dev-a", &d)];
    assert_eq!(offers.next(), told.map(|(key, text)| (key.to_owned(), text.clone())));
}

/// Break: count no offers, and whoever rests as many rows come free at once reads them all.
#[test]
fn one_pass_offers_a_member_five_rows() {
    let case = Case::new();
    case.daemon();
    case.hire("dev-a", "developer");
    let mut offers = case.offers();
    let row = |id| format!("| {id}. ring | free (developer) | `build/co/{id}.py` | 5 | open |\n");
    let rows: String = ["C", "D", "E", "F", "G", "H"].map(row).concat();
    case.plan(&format!("{POINTED}{rows}"));
    assert_eq!(offers.next().len(), 5);
}

/// Breaks: tell the lead before the row's time, again at each pass, or without what a member said; offer the row again to
/// one who heard, or not at all to one who came to rest since; tell of a row that somebody took; or count what was
/// heard and said before the last take.
#[test]
fn a_free_row_nobody_takes_in_three_minutes_goes_to_its_lead_with_what_each_said() {
    let case = Case::new();
    case.daemon();
    case.hire("manager", "manager");
    for key in ["dev-a", "dev-b"] {
        case.hire(key, "developer");
    }
    let mut offers = case.offers();
    let row = "| C. ring | free (developer) | `build/co/C.py` | 5 | open |";
    case.plan(&format!("{POINTED}{row}\n"));
    case.commit_plan();
    let before = Timestamp::now();
    assert_eq!(offers.next().len(), 2);
    let ran = case.co("dev-a", &["take", &case.task, "C", "--not", "It needs a Mac."], "");
    assert_eq!(
        (ran.code, ran.out),
        (Some(0), format!("{} C: left to others.\n", case.task))
    );
    case.hire("dev-c", "developer");
    case.commit_plan();

    assert_eq!(offers.left(before), []);
    let due = offers.left_free.next.expect("the row comes up");
    let after = due.duration_since(before);
    assert!((2..=3).contains(&after.as_mins()), "{after}");
    let lead = format!(
        "Nobody took these free rows in the 3 minutes after their offer. Change what keeps members from them.\n\
         - {} `C`: dev-a: It needs a Mac.; no reason from dev-b",
        case.task
    );
    let told = [("dev-c", case.offer("C", row, &["dev-c"])), ("manager", lead)];
    assert_eq!(offers.left(due), told.map(|(to, text)| (to.to_owned(), text)));
    assert_eq!(offers.left(due), []);

    let ran = case.co("dev-b", &["take", &case.task, "C"], "");
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    assert_eq!((offers.next(), offers.left(due)), (vec![], vec![]), "it is taken");
    let ran = case.co("manager", &["unassign", &case.task, "dev-b"], "");
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    case.commit_plan();
    let again: Vec<String> = offers.next().into_iter().map(|(key, _)| key).collect();
    assert_eq!(again, ["dev-a", "dev-c"], "each but the one it was taken from");
    assert_eq!(offers.left(before), []);
    let due = offers.left_free.next.expect("the row comes up again");
    let [(other, _), (_, lead)] = &offers.left(due)[..] else {
        panic!("one offer and one word to the lead");
    };
    assert_eq!(other, "dev-b", "nobody else wants it");
    assert!(lead.ends_with("`C`: no reason from dev-a, dev-c"), "{lead}");
}

/// Breaks: record the word on a row that somebody has, or on one that is not there.
#[test]
fn only_a_free_row_is_left_to_others() {
    let case = Case::new();
    case.daemon();
    case.hire("dev-a", "developer");
    case.plan(&format!("{POINTED}| C. ring | dev-b | `build/co/C.py` | 5 | open |\n"));
    for (row, why) in [("C", "is not free"), ("D", "0 rows named 'D'")] {
        let ran = case.co("dev-a", &["take", &case.task, row, "--not", "no time"], "");
        assert!(ran.code == Some(1) && ran.err.contains(why), "{}", ran.err);
    }
    assert!(!case.file("events.jsonl").contains("no time"));
}

/// test_an_offer_skips_a_member_a_person_stopped. Break: drop the stop from the filter, and dev-a gets row C while a
/// person's stop stands.
#[test]
fn an_offer_skips_a_member_a_person_stopped() {
    let case = Case::new();
    case.daemon();
    for key in ["dev-a", "dev-c"] {
        case.hire(key, "developer");
    }
    case.stop("dev-a");
    let mut offers = case.offers();
    let row = "| C. ring | free (developer) | `build/co/cli.py` | 5 | open |";
    case.plan(&format!("{POINTED}{row}\n"));
    assert_eq!(offers.next(), [("dev-c".to_owned(), case.offer("C", row, &["dev-c"]))]);
}

/// Breaks: leave the small rows out of the offer, or name them without the sum; offer them again by themselves, and
/// each is woken for row B; or leave a row that anybody heard of lately out of a take, and dev-two gets row A alone.
#[test]
fn an_offer_ends_with_the_small_rows_for_the_same_pull_request_and_one_take_gives_both() {
    let case = Case::new();
    let _post = case.daemon();
    case.hire("dev-ring", "developer");
    case.hire("dev-two", "developer");
    let head = "| row | owner | files | after | points | state |\n|---|---|---|---|---|---|\n";
    case.plan(head);
    case.commit_plan();
    let mut offers = case.offers();
    let row = "| A | free (developer) | a.rs | | 2 | open |";
    case.plan(&format!("{head}{row}\n| B | free (developer) | a.rs | | 1 | open |\n"));
    case.commit_plan();
    let line =
        format!("{row}\nThe take gives you these small ones for the same pull request too, 3 points in all: `B`.");
    let both = case.offer("A", &line, &["dev-ring", "dev-two"]);
    let both = both.replacen("A`.", "A --with B`.", 1);
    assert_eq!(
        offers.next(),
        ["dev-ring", "dev-two"].map(|key| (key.to_owned(), both.clone()))
    );
    let ran = case.co("dev-two", &["take", &case.task, "A"], "");
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    let plan = case.file("plan.md");
    assert_eq!(
        plan.matches("| dev-two (took; was free (developer)) |").count(),
        2,
        "{plan}"
    );
}

/// A freed row goes to the developers, the one with the fewest open points in front, but for the one at work with a row to
/// work on; one whose request waits for its reviews hears it, and so does one at rest, whose points leave room for the
/// row. Breaks: name them as the staff has them, and dev-pr stands in front; offer every developer, and dev-row hears row
/// D; count an open request as work, and dev-pr hears nothing; ask nobody who is at rest, and dev-rest hears nothing;
/// count a session that is down as one at rest, and dev-down hears row D;
/// ask one at rest whatever it has open, and dev-full, with five points in work, hears row D.
#[test]
fn a_freed_row_is_offered_to_developers_with_no_row_to_work_on() {
    let case = Case::new();
    case.daemon();
    for key in ["dev-pr", "dev-row", "dev-idle", "dev-rest", "dev-down", "dev-full"] {
        case.hire(key, "developer");
    }
    let running = [("dev-row", "busy"), ("dev-rest", "idle"), ("dev-full", "idle")];
    let _running = running.map(|(key, status)| case.session(key, status));
    let linked = PrLinked {
        url: pull(URL),
        author: String::new(),
    };
    case.folder
        .append(&case.task, &session("local_dev-pr"), Body::from(linked), None)
        .expect("dev-pr's open PR");
    let free = [
        ("C. ring", 5),
        ("E. bell", 5),
        ("F. gate", 3),
        ("G. door", 5),
        ("H. roof", 5),
    ]
    .map(|(label, points)| format!("| {label} | free (developer) | `build/co/cli.py` | {points} | open |\n"));
    case.plan(&format!("{POINTED}{}", free.concat()));
    for (key, row) in [
        ("dev-row", "C"),
        ("dev-pr", "E"),
        ("dev-rest", "F"),
        ("dev-down", "G"),
        ("dev-full", "H"),
    ] {
        let ran = case.co(key, &["take", &case.task, row], "");
        assert_eq!(ran.code, Some(0), "{}", ran.err);
    }
    case.commit_plan();
    let mut offers = case.offers();
    let held = case.file("plan.md");
    let row = "| D. docs | free (developer) | `docs/flow.md` | 2 | open |";
    case.plan(&format!("{held}{row}\n"));
    case.commit_plan();
    let names = ["dev-idle", "dev-rest", "dev-pr"];
    let offer = case.offer("D", row, &names);
    assert_eq!(offers.next(), names.map(|key| (key.to_owned(), offer.clone())));
}

/// Break: offer the row to whoever had it, and the member just removed is offered its row back.
#[test]
fn a_row_an_unassign_gives_back_is_offered_to_all_but_the_member_it_removed() {
    let case = Case::new();
    case.daemon();
    case.hire("dev-new", "developer");
    case.hire("dev-ring", "developer");
    case.plan(&format!(
        "{POINTED}| C. ring | free (developer) | `build/co/cli.py` | 5 | open |\n"
    ));
    let ran = case.co("dev-new", &["take", &case.task, "C"], "");
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    let mut offers = case.offers();
    let ran = case.co("manager", &["unassign", &case.task, "dev-new"], "");
    assert!(ran.out.contains("is no longer its developer"), "{}", ran.err);
    let plan = case.file("plan.md");
    let freed = plan.lines().find(|line| line.starts_with("| C.")).expect("the row");
    assert_eq!(
        offers.next(),
        [("dev-ring".to_owned(), case.offer("C", freed, &["dev-ring"]))]
    );
}

/// Break: wait for a taker to come to rest, and no lead learns that only the member who lost the row could take it.
#[test]
fn a_row_only_the_removed_member_could_take_is_said_to_the_lead() {
    let case = Case::new();
    case.daemon();
    case.hire("manager", "manager");
    case.hire("dev-new", "developer");
    case.plan(&format!(
        "{POINTED}| C. ring | free (developer) | `build/co/cli.py` | 5 | open |\n"
    ));
    let ran = case.co("dev-new", &["take", &case.task, "C"], "");
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    let mut offers = case.offers();
    let ran = case.co("manager", &["unassign", &case.task, "dev-new"], "");
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    let text = format!(
        "{} row `C` is free, and no member can take it: send it to one.\nOnly dev-new could, from whom it was taken.",
        case.task
    );
    assert_eq!(offers.next(), [("manager".to_owned(), text)]);
}

/// Break: offer it to nobody in silence, and no lead learns that the row waits for a member who is not there.
#[test]
fn a_free_row_no_member_can_take_is_said_to_the_lead() {
    let case = Case::new();
    case.daemon();
    case.hire("manager", "manager");
    let mut offers = case.offers();
    case.plan(&format!(
        "{POINTED}| C. audit | free (security-auditor) | `build/co/cli.py` | 5 | open |\n"
    ));
    let text = format!(
        "{} row `C` is free, and no member can take it: send it to one.",
        case.task
    );
    assert_eq!(offers.next(), [("manager".to_owned(), text)]);
}

/// test_a_brief_that_fails_leaves_the_assignment, for a plan. Break: return the failed brief as the command's
/// refusal, and the lead writes the plan again.
#[test]
fn a_brief_that_fails_is_said_and_the_plan_stays() {
    let case = Case::new();
    case.post(None, Some("disk full"));
    let ran = case.plan_as("manager", OWNED);
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    assert_eq!(
        ran.err,
        format!("co: the brief to local_developer on {} failed: disk full\n", case.task)
    );
    assert_eq!(case.file("plan.md"), OWNED);
}

/// Breaks: ask the question without `blocks`; take an `--option` as an answer; write the blocker where no daemon runs.
#[test]
fn a_blocker_is_a_question_that_holds_its_task() {
    let case = Case::new();
    let args = ["block", &case.task, "stuck", "--why", "The oven is cold."];
    let ran = case.co("developer", &[&args[..], &["--option", "wait"]].concat(), "");
    assert_eq!(ran.code, Some(2));
    assert!(
        ran.err.contains("--choice \"yes: ") && ran.err.contains("--why"),
        "{}",
        ran.err
    );
    let ran = case.co("developer", &args, "");
    assert_eq!((ran.code, ran.out.as_str()), (Some(1), ""), "{}", ran.err);

    let placed = Placed {
        id: "Q-0001".parse().expect("a question"),
        to: "team-lead".to_owned(),
        members: vec!["dry-team-lead".parse().expect("a name")],
        item: None,
    };
    let stand_in = StandIn {
        home: case.home.path(),
        tasks: case.folder.root(),
    };
    stand_in.serve(move |asked: Request<Asking>| {
        let ask = asked.ask;
        match asked.route == AskRoute::NAME && ask.blocks && ask.what == "stuck" {
            true => Answer::of(&placed),
            false => Answer::refused("no blocker"),
        }
    });
    let ran = case.co("developer", &args, "");
    assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""));
    assert!(ran.out.starts_with("Q-0001 "), "{}", ran.out);
    let task = case.folder.store().load(&case.task).expect("the task");
    assert!(task.blockers.is_empty());
}

/// Break: check the queue for the answer to a blocker, and it does not run while the daemon is down.
#[test]
fn the_answer_to_a_blocker_runs_with_no_daemon() {
    let case = Case::new();
    let blocker = Blocker {
        id: "B1".to_owned(),
        role: "developer".to_owned(),
        what: "stuck".to_owned(),
        to: "team-lead".to_owned(),
        options: Vec::new(),
        recommend: "go".to_owned(),
        details: None,
    };
    case.folder
        .append(&case.task, &session("local_developer"), blocker.into(), None)
        .expect("a blocker");
    let ran = case.co("team-lead", &["resolve", &case.task, "B1", "go"], "");
    assert_eq!((ran.code, ran.out.as_str(), ran.err.as_str()), (Some(0), "", ""));
    let task = case.folder.store().load(&case.task).expect("the task");
    assert_eq!(task.resolutions.len(), 1);
    let ran = case.co("team-lead", &["resolve", &case.task, "B1", "again"], "");
    assert_eq!(ran.code, Some(1));
    assert_eq!(ran.err, format!("co: no open blocker B1 in {}.\n", case.task));
}

/// Breaks: print the written text instead of its diff, and the lead cannot see what changed; print nothing for an
/// unchanged write; read the base from standard input, and the body and its base are one text.
#[test]
fn a_plan_write_prints_its_diff_and_refuses_a_base_that_moved() {
    let case = Case::new();
    case.daemon();
    let held = case
        .folder
        .store()
        .text(&case.task, TaskFile::Plan)
        .expect("the held plan");
    let base = case.saved("base.md", &held);
    let write = |base: &str| {
        let args = ["plan", &case.task, "plan.md", "--body-file", "-", "--base-file", base];
        case.co("manager", &args, PLAN)
    };
    let ran = write(&base);
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    assert!(ran.out.starts_with("--- plan.md before\n+++ plan.md\n"), "{}", ran.out);
    assert!(
        ran.out.contains(concat!(
            "\n+| A. the docs | free (developer) | ",
            name!(),
            ": docs/flow.md | 2 | open |\n"
        )),
        "{}",
        ran.out
    );
    assert_eq!(case.file("plan.md"), PLAN);
    let ran = write(&case.saved("now.md", PLAN));
    assert_eq!(
        ran.out,
        format!("{}: plan.md holds this text\n", case.task),
        "{}",
        ran.err
    );
    let ran = write(&base);
    assert_eq!(ran.code, Some(1));
    assert!(ran.err.starts_with("co: "), "{}", ran.err);
    assert_eq!(case.file("plan.md"), PLAN);
    let ran = write("-");
    assert_eq!(
        ran.err,
        "co: --base-file names a file, not standard input: save a copy of `.tasks/<task>/<file>` to one first.\n"
    );
}

/// Breaks: print the route without the roles that agree it, and the manager does not learn whom to ask; parse an
/// unknown step as some other step, and the task moves where nobody asked.
#[test]
fn a_step_moves_the_task_and_the_route_names_who_agrees_it() {
    let case = Case::new();
    case.daemon();
    let task = case.folder.create("Routed", &session("local_manager")).id;
    let ran = case.co("manager", &["step", &task, "triage"], "");
    assert_eq!((ran.code, ran.out.as_str(), ran.err.as_str()), (Some(0), "", ""));
    let moved = case.folder.store().load(&task).expect("the task");
    assert_eq!(moved.step(), Step::Triage);
    let ran = case.co("manager", &["route", &task, "--yes", "security, "], "");
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    let route = case
        .folder
        .routing()
        .route(&BTreeSet::from(["security".to_owned()]))
        .expect("the build's route");
    assert!(!route.agree.is_empty(), "a security answer needs agreement");
    assert_eq!(
        ran.out,
        format!("{task}: {}, agreement from {}\n", route.name, route.agree.join(", "))
    );
    let ran = case.co("manager", &["step", &task, "nowhere"], "");
    assert_eq!(ran.code, Some(2));
    assert!(ran.err.contains("no step \"nowhere\""), "{}", ran.err);
}

/// test_task.py's assign through the command line: the assigned session hears its brief as an ask, the task's other
/// team lead hears that it joined, and its own `co plan` write lands. Break: send no brief, and the lead's mail is
/// empty.
#[test]
fn an_assigned_team_lead_hears_its_brief_and_writes_the_plan() {
    let case = Case::new();
    let post = case.daemon();

    let args = ["assign", &case.task, "team-lead", "local_lead2", "--name", "lead-2x"];
    let ran = case.co("manager", &args, "");
    assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""), "{}", ran.err);
    let mail = post.mail("lead2");
    let opening = format!("{} Gate dry run: you are its team-lead.", case.task);
    assert!(
        matches!(&mail[..], [(Kind::Ask, brief)] if brief.starts_with(&opening)),
        "{mail:?}"
    );
    assert_eq!(
        post.inbox("team-lead"),
        [format!("lead-2x joined {} as team-lead.", case.task)]
    );
    let planned = case.plan_as("lead2", PLAN);
    assert_eq!(planned.code, Some(0), "{}", planned.err);
    assert_eq!(
        case.folder.store().text(&case.task, TaskFile::Plan).expect("the plan"),
        PLAN
    );
}

/// Breaks: print nothing on an unassign, and the manager cannot tell which member left; print nothing on a handover
/// that moved nothing, and the manager cannot tell it from one that worked.
#[test]
fn an_unassign_and_a_handover_say_what_they_did() {
    let case = Case::new();
    case.daemon();
    let ran = case.co("manager", &["unassign", &case.task, "dry-architect"], "");
    assert_eq!(
        ran.out,
        format!(
            "{}: dry-architect (local_architect) is no longer its architect\n",
            case.task
        ),
        "{}",
        ran.err
    );
    let ran = case.co("manager", &["handover", "local_gone", "local_manager"], "");
    assert_eq!(ran.out, "local_gone manages no open task\n", "{}", ran.err);
}

/// `co` as its command line reads a task action.
#[derive(Parser)]
struct Line {
    #[command(subcommand)]
    action: CompanyArgs,
}

/// `co <args>` as its command line reads it.
fn action(args: &[&str]) -> CompanyArgs {
    Line::try_parse_from(["co"].iter().chain(args))
        .expect("a task action")
        .action
}

/// co-fixtures' staffed task with PR 9 at [`HEAD`] changing `build/approvals.toml`, a gate path, on a fake GitHub, so
/// the developer, a peer developer, the security auditor, the architect and the team lead are required, and a daemon
/// that takes each notice sent to it, as test_flow.py's VerdictWithMessage runs `co verdict`.
pub(crate) struct Desk {
    case: Case,
    /// The shipped build but for `reviews.toml`, which lists no seat whose review is typed.
    build: PathBuf,
    github: FakeGitHub,
    /// Each notice the daemon took.
    sent: Post,
}

impl Desk {
    pub(crate) fn new() -> Desk {
        Desk::answering(None)
    }

    /// The staffed task.
    pub(crate) fn task(&self) -> &str {
        &self.case.task
    }

    /// The path of a file `name` that holds `text`.
    pub(crate) fn saved(&self, name: &str, text: &str) -> String {
        self.case.saved(name, text)
    }

    /// The staffed task's plan.
    pub(crate) fn plan(&self) -> String {
        let plan = self.case.folder.store().text(&self.case.task, TaskFile::Plan);
        plan.expect("the plan")
    }

    /// What `co task show` prints of it.
    pub(crate) fn shown(&self) -> String {
        let shown = self.case.co("manager", &["task", "show", &self.case.task], "");
        assert_eq!(shown.code, Some(0), "{}", shown.err);
        shown.out
    }

    /// Writes `text` as that plan, past the command.
    pub(crate) fn plans(&self, text: &str) {
        fs::write(self.case.path("plan.md"), text).expect("a plan");
    }

    /// Records the request `url` as one of `row` that merged, at the folder's clock, days before any command here.
    pub(crate) fn merged(&self, url: &str, row: &str) {
        let of = PrRow {
            url: pull(url),
            row: row.to_owned(),
            beside: Vec::new(),
        };
        let settled = PrSettled {
            url: pull(url),
            state: PrState::Merged,
        };
        for body in [linked(url), of.into(), settled.into()] {
            let written = self
                .case
                .folder
                .append(&self.case.task, &session("local_developer"), body, None);
            written.expect("an event");
        }
    }

    /// Puts `now` where the routing table says `was`.
    pub(crate) fn routes(&self, was: &str, now: &str) {
        let routing = self.build.join("routing.toml");
        let table = fs::read_to_string(&routing).expect("the routing table");
        assert!(table.contains(was), "{table}");
        fs::remove_file(&routing).expect("the link to it");
        fs::write(&routing, table.replacen(was, now, 1)).expect("a routing table");
    }

    /// What `co <args>` prints for the member `local_<key>`.
    pub(crate) fn runs(&self, key: &str, args: &[&str]) -> Result<String, Refusal> {
        let env = self.env(key);
        let mut out = Vec::new();
        let mut ctx = Context {
            company: co_cli::Company::new(&env, Build::at(&self.build), SystemClock),
            out: &mut out,
        };
        assert_eq!(ctx.run(action(args))?, ExitCode::SUCCESS);
        Ok(String::from_utf8(out).expect("text"))
    }

    /// The desk whose daemon refuses each notice with `refusal`, when one is named.
    fn answering(refusal: Option<&str>) -> Desk {
        let case = Case::new();
        let build = case.folder.suite().root().join("build");
        fs::create_dir_all(&build).expect("a build folder");
        let shipped = Build::compiled();
        for entry in fs::read_dir(shipped.path())
            .expect("the shipped build")
            .map_while(Result::ok)
        {
            if entry.file_name() != "reviews.toml" {
                symlink(entry.path(), build.join(entry.file_name())).expect("a shipped file");
            }
        }
        let roles = case.folder.suite().root().join(".claude");
        symlink(shipped.path().join("..").join(".claude"), roles).expect("the shipped roles");
        fs::write(build.join("reviews.toml"), "roles = []\n").expect("no typed seats");
        let mut github = FakeGitHub::new();
        github.add(URL, HEAD, &["build/approvals.toml"]);
        let sent = case.post(None, refusal);
        Desk {
            case,
            build,
            github,
            sent,
        }
    }

    /// The environment of the member `local_<key>` on this desk's store, with no Claude session of its own, as the
    /// staffed task holds it.
    fn env(&self, key: &str) -> Env {
        Env(BTreeMap::from([
            (
                OsString::from("CO_STORE"),
                self.case.folder.root().as_os_str().to_owned(),
            ),
            (OsString::from("HOME"), self.case.home.path().as_os_str().to_owned()),
            (
                OsString::from("CLAUDE_CODE_HOST_SESSION_ID"),
                OsString::from(format!("local_{key}")),
            ),
        ]))
    }

    /// `co verdict <task> <args>` by the member `local_<key>`, GitHub answering from the fake: what it printed.
    fn verdict(&self, key: &str, args: &[&str]) -> Result<String, Refusal> {
        let line = [&["verdict", self.case.task.as_str()], args].concat();
        let CompanyArgs::Verdict(verdict) = action(&line) else {
            panic!("{line:?} is no verdict");
        };
        let env = self.env(key);
        let company = co_cli::Company::new(&env, Build::at(&self.build), SystemClock);
        let mut out = Vec::new();
        // The store `co verdict` writes through: the folder `CO_STORE` names, on the system clock.
        let store = Store::folder(self.case.folder.root());
        let reads = VerdictReads {
            github: &self.github,
            carry: Some(Carry::new(
                &self.github,
                Known::home(company.home()?),
                Carry::monotonic(),
            )),
        };
        verdict.record(&company, &store, reads, &mut out)?;
        Ok(String::from_utf8(out).expect("text"))
    }

    /// `key`'s verdict on PR 9 at [`HEAD`] with `args`, which must record.
    fn judge(&self, key: &str, args: &[&str]) -> String {
        let line = [&[URL], args, &["--sha", HEAD]].concat();
        self.verdict(key, &line)
            .unwrap_or_else(|e| panic!("{key} {args:?}: {e}"))
    }

    /// Each of `keys` approves PR 9 at [`HEAD`]: what they printed.
    fn approve(&self, keys: &[&str]) -> String {
        keys.iter().map(|key| self.judge(key, &["approve"])).collect()
    }

    /// The notices sent to `local_<key>` since the last read, which this read takes.
    fn inbox(&self, key: &str) -> Vec<String> {
        self.sent.inbox(key)
    }

    /// `key`, staffed as `local_<key>`, fired.
    fn fire(&self, key: &str) {
        self.case.hire(key, "developer");
        let fired = Change::Fired {
            at: "2026-12-17T11:00:00+00:00".parse::<At>().expect("a moment"),
            name: key.to_owned(),
        };
        let line = fired.line().expect("a roster line");
        self.case
            .folder
            .store()
            .log(FOLDER, "staff", |_| Ok::<_, StoreError>(vec![line]))
            .expect("fired");
    }

    /// PR 9's thread in the task's folder.
    fn thread(&self) -> PathBuf {
        self.case
            .path("threads")
            .join(format!("{}-9.md", REPO.replace('/', "-")))
    }

    /// The message the PR's developer gets once every seat answered the head, naming `by` as asking for changes.
    fn fold(&self, by: &str) -> String {
        format!(
            "{}: {by} asked for changes on {URL} at {HEAD}; every seat has answered it, so fold them into one push.\n\
             Findings: {}",
            self.case.task,
            self.thread().display()
        )
    }
}

/// test_one_write_one_wake_up_named_subagent. Breaks: print no `thread:` line, and the writer cannot name the thread
/// it wrote; print no sent line, and it does not know the developer heard.
#[test]
fn a_subagents_changes_is_one_event_that_tells_the_developer_and_wakes_no_one_else() {
    let desk = Desk::new();
    desk.approve(&["developer", "peer", "security-auditor", "architect"]);
    let before = desk
        .case
        .folder
        .store()
        .load(&desk.case.task)
        .expect("the task")
        .events
        .len();
    let body = desk.case.saved("finding.md", "## Finding\nThe lock leaks.");
    let args = [
        URL,
        "changes",
        "--sha",
        HEAD,
        "--for",
        "team-lead",
        "--name",
        "arch-58",
        "--note",
        "lock order",
        "--body-file",
        &body,
    ];
    let out = desk.verdict("manager", &args).expect("recorded");
    let task = desk.case.folder.store().load(&desk.case.task).expect("the task");
    assert_eq!(
        task.events.len(),
        before + 1,
        "one event carries the verdict and the message"
    );
    assert_eq!(
        out,
        format!(
            "recorded: team-lead (arch-58) changes on {URL} at {HEAD}\nthread: {}\n\
             sent M-0001 to local_developer: dry-developer; rang the session of dry-developer\n",
            desk.thread().display()
        ),
        "the message woke the developer; nobody is left to notify"
    );
    let thread = fs::read_to_string(desk.thread()).expect("the thread");
    assert!(
        thread.contains(&format!(
            "· team-lead (arch-58) at {} · changes\n\n## Finding\nThe lock leaks.\n",
            &HEAD[..7]
        )),
        "{thread}"
    );
    assert!(
        !thread.contains("lock order"),
        "the note stays in status.md when a message is given"
    );
}

/// test_changes_reach_the_developer_once_every_seat_has_answered_the_head. Break: drop the `unanswered`
/// check from `send_back`, and the auditor's changes reach the developer before the peer has read the head; send them
/// as any notice, and the developer's session sleeps on.
#[test]
fn changes_reach_the_developer_once_every_seat_has_answered_the_head() {
    let desk = Desk::new();
    desk.approve(&["developer", "architect"]);
    desk.judge("security-auditor", &["changes", "--note", "lock order"]);
    assert_eq!(
        desk.inbox("developer"),
        Vec::<String>::new(),
        "the peer has not answered the head"
    );
    desk.judge("peer", &["changes", "--note", "a race"]);
    assert_eq!(
        desk.inbox("developer"),
        Vec::<String>::new(),
        "the team lead has not answered the head"
    );
    desk.judge("team-lead", &["changes", "--note", "both"]);
    let fold = desk.fold("security-auditor (dry-security-auditor), developer (dry-peer), team-lead (dry-team-lead)");
    assert_eq!(desk.sent.mail("developer"), [(Kind::Prompt, fold)]);
    assert_eq!(
        desk.inbox("team-lead"),
        Vec::<String>::new(),
        "changes go to the developer alone"
    );
}

/// test_an_approve_after_the_round_ended_sends_nothing_again. Break: drop the check of the task before the approve in `send_back`, and the developer is told to fold
/// the same changes twice.
#[test]
fn the_changes_go_back_once_however_many_approves_follow() {
    let desk = Desk::new();
    desk.approve(&["developer", "security-auditor", "architect"]);
    desk.judge("peer", &["changes", "--note", "a race"]);
    assert_eq!(
        desk.inbox("developer"),
        Vec::<String>::new(),
        "the team lead has not answered the head"
    );
    desk.judge("team-lead", &["changes", "--note", "the race stands"]);
    assert_eq!(desk.inbox("developer").len(), 1);
    desk.approve(&["security-auditor", "architect"]);
    assert_eq!(
        desk.inbox("developer"),
        Vec::<String>::new(),
        "the same changes are not sent twice"
    );
}

/// test_changes_the_team_lead_approved_over_reach_nobody. Break: drop the lead's approve check in
/// `send_back`, and the developer is told to fold findings the lead dropped.
#[test]
fn changes_the_team_lead_approved_over_reach_nobody() {
    let desk = Desk::new();
    desk.approve(&["developer"]);
    desk.judge("security-auditor", &["changes", "--note", "lock order"]);
    desk.approve(&["team-lead", "architect", "peer"]);
    assert_eq!(desk.inbox("developer"), Vec::<String>::new());
}

/// test_the_last_seats_approve_sends_the_changes_back. Break: return early on an approve in `send_back`, and the
/// changes given first never reach the developer.
#[test]
fn the_last_seats_approve_sends_the_changes_back() {
    let desk = Desk::new();
    desk.approve(&["developer", "architect"]);
    desk.judge("team-lead", &["changes", "--note", "a name"]);
    desk.judge("security-auditor", &["changes", "--note", "lock order"]);
    desk.approve(&["peer"]);
    assert_eq!(
        desk.inbox("developer"),
        [desk.fold("team-lead (dry-team-lead), security-auditor (dry-security-auditor)")]
    );
}

/// test_an_approve_verdict_messages_nobody and test_the_authors_own_changes_verdict_messages_nobody. Break: drop the
/// self-reviewer check in `send_back`, and the author's own `changes` after the round tells it the round's findings
/// again.
#[test]
fn an_approve_and_the_authors_own_changes_message_nobody() {
    let desk = Desk::new();
    let out = desk.judge("developer", &["changes", "--note", "not yet"]);
    assert!(!out.contains("sent M-"), "{out}");
    desk.approve(&["developer"]);
    let out = desk.approve(&["security-auditor"]);
    assert!(!out.contains("sent M-"), "{out}");
    assert_eq!(desk.sent.waiting(), 0);
    desk.approve(&["architect"]);
    desk.judge("peer", &["changes", "--note", "a race"]);
    desk.judge("team-lead", &["changes", "--note", "it stands"]);
    assert_eq!(desk.inbox("developer").len(), 1);
    let out = desk.judge("developer", &["changes", "--note", "folding"]);
    assert!(!out.contains("sent M-"), "{out}");
    assert_eq!(desk.inbox("developer"), Vec::<String>::new());
}

/// The one asked to fold knows its own findings: with the author fired, the team lead's lone `changes` tells nobody.
/// Break: send whenever any seat objects, and the lead is told to fold its own findings.
#[test]
fn the_one_asked_to_fold_hears_nothing_of_its_own_changes() {
    let desk = Desk::new();
    desk.fire("developer");
    desk.approve(&["peer", "security-auditor", "architect"]);
    let out = desk.judge("team-lead", &["changes", "--note", "a name"]);
    assert!(!out.contains("sent M-"), "{out}");
    assert_eq!(desk.sent.waiting(), 0);
}

/// test_a_changes_verdict_on_a_fired_authors_pr_messages_the_team_lead. Break: send to the author's member id
/// whatever the staff says, and a fired developer gets the findings.
#[test]
fn a_changes_on_a_fired_authors_pr_goes_to_the_team_lead_once_it_ruled() {
    let desk = Desk::new();
    desk.fire("developer");
    desk.approve(&["peer", "security-auditor", "team-lead"]);
    desk.judge("architect", &["changes", "--note", "lock order"]);
    assert_eq!(
        desk.inbox("team-lead"),
        Vec::<String>::new(),
        "the architect's changes after the lead's approve are its call"
    );
    let out = desk.judge("team-lead", &["changes", "--note", "it stands"]);
    assert!(out.contains("sent M-0001 to local_team-lead: dry-team-lead"), "{out}");
    assert_eq!(desk.inbox("team-lead").len(), 1);
}

/// test_with_the_author_and_the_team_lead_fired_the_manager_hears and test_a_manager_completing_the_head_for_another
/// _seat_hears_the_changes. Break: return early when the writer is the one asked, and the peer's findings reach
/// nobody.
#[test]
fn with_the_author_and_the_team_lead_fired_the_manager_hears_the_changes() {
    let desk = Desk::new();
    desk.approve(&["security-auditor", "team-lead", "architect"]);
    desk.fire("developer");
    desk.fire("team-lead");
    desk.judge("peer", &["changes", "--note", "a race"]);
    assert_eq!(
        desk.inbox("manager"),
        Vec::<String>::new(),
        "the lead has not ruled on the peer's changes"
    );
    desk.judge("manager", &["changes", "--for", "team-lead"]);
    assert_eq!(desk.inbox("manager"), [desk.fold("developer (dry-peer), team-lead")]);
    assert_eq!(desk.inbox("team-lead"), Vec::<String>::new());
}

/// test_a_changes_after_the_team_leads_approve_waits_for_its_call. Break: drop both the `unanswered` and the
/// lead's approve checks from `send_back`, and the developer is told to fold before the lead decides.
#[test]
fn a_changes_after_the_team_leads_approve_waits_for_its_call() {
    let desk = Desk::new();
    desk.approve(&["developer", "peer", "security-auditor", "team-lead", "architect"]);
    desk.inbox("team-lead");
    desk.judge("security-auditor", &["changes", "--note", "lock order"]);
    assert_eq!(
        desk.inbox("developer"),
        Vec::<String>::new(),
        "the lead has not ruled on the auditor's changes"
    );
    desk.judge("team-lead", &["changes", "--note", "it stands"]);
    assert_eq!(desk.inbox("developer").len(), 1);
}

/// The daemon hears of each approve and tells the author once the last came. Breaks: tell it of a `changes`; tell it of
/// the last approve alone, which `co verdict` cannot know for sure; message the team lead, or name the one that merges
/// for the writer to wake.
#[test]
fn an_approve_is_handed_to_the_daemon_and_wakes_nobody_once_the_reviews_are_complete() {
    let desk = Desk::new();
    let approved = || desk.sent.1.lock().expect("the queue").approved.len();
    desk.judge("team-lead", &["changes", "--note", "a name"]);
    assert_eq!(approved(), 0);
    desk.approve(&["developer", "security-auditor", "team-lead", "architect"]);
    assert_eq!(approved(), 4);
    let out = desk.approve(&["peer"]);
    assert_eq!(desk.sent.1.lock().expect("the queue").approved, vec![pull(URL); 5]);
    assert!(!out.contains("notify ") && !out.contains("sent M-"), "{out}");
    assert_eq!(desk.sent.waiting(), 0);
}

/// test_a_message_that_fails_leaves_the_verdict. Breaks: return a failed send, to the developer or to the daemon, as
/// the command's refusal, and the member reruns a verdict that landed.
#[test]
fn a_message_that_fails_leaves_the_verdict_and_names_whom_to_wake() {
    let desk = Desk::answering(Some("disk full"));
    let approved = desk.approve(&["developer", "peer", "security-auditor", "architect"]);
    assert!(approved.contains("recorded: developer approve"), "{approved}");
    let out = desk.judge("team-lead", &["changes", "--note", "a name"]);
    assert_eq!(
        out,
        format!(
            "recorded: team-lead changes on {URL} at {HEAD}\nthread: {path}\n\
             notify local_developer (dry-developer): your turn: {path} at {}\n",
            &HEAD[..7],
            path = desk.thread().display()
        )
    );
    let desk = Desk::answering(Some("disk full"));
    desk.approve(&["developer", "security-auditor", "team-lead", "architect"]);
    let out = desk.approve(&["peer"]);
    assert!(
        out.starts_with(&format!("recorded: developer approve on {URL} at {HEAD}\n")),
        "{out}"
    );
    assert!(!out.contains("notify "), "the merge is the author's to ask for: {out}");
    let task = desk.case.folder.store().load(&desk.case.task).expect("the task");
    let last = task.verdicts().next_back().expect("a verdict");
    assert_eq!((last.session, last.body.role.as_str()), ("local_peer", "developer"));
}

/// A verdict whose PR's carry GitHub does not tell is recorded and exits well, naming nobody's turn; a `changes` says
/// that the developer was not told, and how to tell it. Breaks: return the failed read as the command's refusal, and the
/// member reruns a verdict that landed; leave `untold` out, and the reviewer takes the developer for told.
#[test]
fn a_carry_github_does_not_tell_leaves_the_verdict() {
    let mut desk = Desk::answering(None);
    desk.github.parents_fail = true;
    let recorded = |out: &str, decision: &str| {
        let thread = desk.thread();
        let line = format!(
            "recorded: developer {decision} on {URL} at {HEAD}\nthread: {}\n",
            thread.display()
        );
        out.strip_prefix(&line).map(str::to_owned)
    };
    let out = desk.judge("peer", &["approve"]);
    assert_eq!(recorded(&out, "approve").as_deref(), Some(""), "{out}");
    let out = desk.judge("peer", &["changes", "--note", "a name"]);
    let untold = "local_developer (dry-developer) was not told of your changes: write to it with `co msg send \
                  local_developer --body-file -`\n";
    let told = recorded(&out, "changes").unwrap_or_default();
    assert!(told.starts_with(untold), "{out}");
    let task = desk.case.folder.store().load(&desk.case.task).expect("the task");
    let last = task.verdicts().next_back().expect("a verdict");
    assert_eq!(last.session, "local_peer");
}

/// test_a_pr_a_person_merged_is_no_ones_turn_once_synced: a late verdict on a merged PR wakes no one, the manager
/// included. Breaks: wake the managers when the turn names nobody, and the manager is asked to act on a merged PR;
/// say nothing, and the writer cannot tell the PR settled.
#[test]
fn a_late_verdict_on_a_merged_pr_wakes_no_one() {
    let desk = Desk::new();
    desk.approve(&["developer", "team-lead"]);
    let settled = Body::from(PrSettled {
        url: pull(URL),
        state: PrState::Merged,
    });
    desk.case
        .folder
        .append(&desk.case.task, &session("local_manager"), settled, None)
        .expect("settled");
    let typed = desk.case.saved(
        "findings.json",
        r#"{"decision": "approve", "read": "whole", "findings": [], "components": [{"name": "callers", "held": true, "why": "none changed"}]}"#,
    );
    let out = desk
        .verdict("peer", &[URL, "--sha", HEAD, "--findings", &typed])
        .expect("recorded");
    assert!(!out.contains("notify"), "{out}");
    assert!(out.contains("\nmerged: no one to wake\n"), "{out}");
}

/// A verdict on a PR GitHub reports merged, while the task holds no settle for it, wakes no one and records the
/// settle, so later readers of the task find the PR merged too. Breaks: read only the task's settles, and a post-merge
/// approve wakes the PR's team lead (issue 772); print the line but record nothing, and the task keeps the PR open.
#[test]
fn a_verdict_on_a_pr_github_reports_merged_records_it_settled_and_wakes_no_one() {
    let mut desk = Desk::new();
    desk.approve(&["developer", "team-lead"]);
    desk.github.prs.get_mut(URL).expect("the PR").state = PrState::Merged;
    let out = desk.judge("peer", &["approve"]);
    assert!(!out.contains("notify"), "{out}");
    assert!(out.contains("\nmerged: no one to wake\n"), "{out}");
    let task = desk.case.folder.store().load(&desk.case.task).expect("the task");
    let settled = task.settled.get(&pull(URL)).map(|settled| settled.body.state);
    assert_eq!(settled, Some(PrState::Merged));
}

/// Breaks: drop the checks from the `recorded:` line, and the member cannot see which it recorded; split `--checks`
/// without trimming, and a spaced list records ` lint`; print no `notify` line, and the writer wakes nobody; let the next
/// verdict through without `--met`, or lose what it says, and nobody answers for what a review missed.
#[test]
fn a_verdict_prints_its_checks_its_thread_and_whom_it_wakes() {
    let desk = Desk::new();
    desk.approve(&["peer", "security-auditor", "team-lead", "architect"]);
    let out = desk.judge("developer", &["approve", "--checks", "build, lint,,test"]);
    assert_eq!(
        out,
        format!(
            "recorded: developer approve on {URL} at {HEAD}, checks build, lint, test\nthread: {path}\n",
            path = desk.thread().display()
        )
    );
    let out = desk.judge("peer", &["changes", "--note", "a race"]);
    let owed = format!("\n1. you took your yes on {URL} back at the same commit\n");
    let (told, asked) = out.split_once("Your reviews missed something:").expect("a question");
    assert_eq!(
        told,
        format!(
            "recorded: developer changes on {URL} at {HEAD}\nthread: {path}\n\
             notify local_team-lead (dry-team-lead): your turn: {path} at {}\n",
            &HEAD[..7],
            path = desk.thread().display()
        )
    );
    assert!(asked.starts_with(&owed), "{asked}");
    let next = [URL, "approve", "--sha", HEAD];
    let refused = desk.verdict("peer", &next).expect_err("an answer is owed").to_string();
    assert!(refused.contains(&owed), "{refused}");
    let answer = ["--met", "1=once the race shows only under load"];
    let out = desk.verdict("peer", &[&next[..], &answer].concat()).expect("recorded");
    assert!(!out.contains("Your reviews missed"), "{out}");
}

/// A typed approve over a finding the team lead leaves open asks the daemon for the message it names, and prints what
/// that says. Breaks: take the id without asking, and the review is refused as naming a message nobody read; print
/// nothing of it, and a wrong number passes unseen.
#[test]
fn an_approve_over_a_decided_finding_reads_the_lead_s_message() {
    let desk = Desk::new();
    let part = r#""components": [{"name": "callers", "held": true, "why": "none changed"}]"#;
    let review = |file: &str, rest: &str| {
        let typed = desk
            .case
            .saved(file, &format!(r#"{{"read": "whole", {part}, {rest}}}"#));
        desk.verdict("peer", &[URL, "--sha", HEAD, "--findings", &typed])
    };
    let found = r#""decision": "changes", "findings": [{"where": "build/approvals.toml:1", "text": "t", "trigger": "realistic", "fix": "small", "rule": "none"}]"#;
    review("changes.json", found).expect("recorded");
    let left = |id: &str| {
        format!(
            r#""decision": "approve", "findings": [], "prior": [{{"finding": 1, "fixed": false, "decided": "{id}"}}]"#
        )
    };
    let refusal = review("unread.json", &left("the lead")).expect_err("no id").to_string();
    assert!(refusal.starts_with("--findings: decided: "), "{refusal}");
    let out = review("approve.json", &left("M-0007")).expect("recorded");
    assert!(
        out.contains(
            "\nleft open by M-0007, sent 2026-12-17T16:26:38+00:00: \"Finding 1 stays open.\"\n  Warning: it is older \
             than the finding, made at "
        ),
        "{out}"
    );
    let thread = fs::read_to_string(desk.thread()).expect("the thread");
    assert!(
        thread.contains("- 1: not fixed, the team lead leaves it open in M-0007"),
        "{thread}"
    );
}

/// Breaks: record a verdict where none is given; ask at another commit than the head; take a command that names a note or
/// checks for the question; record an approve that leaves its question open.
#[test]
fn a_verdict_without_a_decision_asks_the_reviewer_and_records_none() {
    let desk = Desk::new();
    let questions = desk.build.join("questions.toml");
    fs::remove_file(&questions).expect("the shipped questions");
    let refused = desk.verdict("peer", &[URL]).expect_err("nothing is asked").to_string();
    assert!(refused.starts_with("name the decision"), "{refused}");
    fs::write(
        &questions,
        r#"author = "Show each."
asked_at_once = { small = 3, large = 5, lines = 100 }
[[set]]
name = "own"
role = "developer"
any = true
[[set.question]]
name = "case"
text = "Which input is untried?"
card = "cards/developer.md:5"
"#,
    )
    .expect("questions of a role");
    let asked = desk.verdict("peer", &[URL]).expect("the questions");
    assert!(asked.contains("- case: Which input is untried?\n"), "{asked}");
    assert_eq!(desk.verdict("peer", &[URL, "--sha", HEAD]).expect("the same"), asked);
    assert!(!desk.thread().exists(), "no verdict is recorded");
    assert_eq!(desk.sent.waiting(), 0);
    let other = desk.verdict("peer", &[URL, "--sha", &"c".repeat(40)]);
    assert!(other.expect_err("not the head").to_string().contains(" is at "));
    let noted = desk.verdict("peer", &[URL, "--sha", HEAD, "--note", "a race"]);
    assert!(
        noted
            .expect_err("no decision")
            .to_string()
            .starts_with("name the decision")
    );
    let refused = desk.verdict("peer", &[URL, "approve", "--sha", HEAD]);
    let refused = refused.expect_err("a question is open").to_string();
    assert!(
        refused.contains("no verdict is recorded: 1 question(s) of your role have no answer."),
        "{refused}"
    );
    assert!(!desk.thread().exists(), "no verdict is recorded");
}

/// Breaks: record a review of a draft; refuse its author's; lose the words; print none once it is ready; or print them
/// again after the verdict.
#[test]
fn a_review_of_a_draft_is_not_recorded_and_its_words_wait() {
    let mut desk = Desk::new();
    desk.github.drafts.insert(URL.to_owned());
    let refused = desk.verdict("peer", &[URL]).expect_err("a draft").to_string();
    assert!(refused.contains("is a draft") && !refused.contains("kept"), "{refused}");
    let early = desk.verdict("peer", &[URL, "changes", "--sha", HEAD, "--note", "a race in the menu"]);
    let early = early.expect_err("a draft").to_string();
    assert!(
        early.contains("is a draft") && early.contains("Your words are kept"),
        "{early}"
    );
    assert!(!desk.thread().exists(), "no verdict is recorded");
    desk.judge("developer", &["approve"]);

    desk.github.drafts.clear();
    let offered = desk.verdict("peer", &[URL]).expect("the words");
    for part in ["a race in the menu", "changes", HEAD] {
        assert!(offered.contains(part), "{part}: {offered}");
    }
    desk.judge("peer", &["approve"]);
    let none = desk.verdict("peer", &[URL]).expect_err("nothing is kept").to_string();
    assert!(none.starts_with("name the decision"), "{none}");
}

/// A route agreement names no PR, so it prints no thread and sends nothing. Break: print a thread for any subject,
/// and a route verdict names a file that is no thread.
#[test]
fn a_verdict_on_no_pr_prints_only_what_it_recorded() {
    let desk = Desk::new();
    let out = desk
        .verdict("security-auditor", &["route", "approve"])
        .expect("recorded");
    assert_eq!(out, "recorded: security-auditor approve on route\n");
    assert_eq!(desk.sent.waiting(), 0);
}

/// Breaks: let a `changes` wait on the queue, and a reviewer with an open ask cannot stop a PR; let an approve
/// skip it, and a member steps forward past its asks; or let a diff wait, and who is asked to read a change can't.
#[test]
fn a_changes_verdict_stops_at_once_an_approve_waits_on_the_queue_and_a_diff_never() {
    let suite = TempDir::new().expect("a folder");
    let changes = suite.path().join("changes.json");
    fs::write(
        &changes,
        r#"{"decision": "changes", "read": "whole", "findings": [], "components": []}"#,
    )
    .expect("findings");
    let typed = changes.display().to_string();
    let cases: [(&[&str], QueueCheck); 5] = [
        (&["verdict", "T-0001", URL, "approve"], QueueCheck::Forward),
        (&["verdict", "T-0001", URL, "changes"], QueueCheck::Stop(Stop::Changes)),
        (
            &["verdict", "T-0001", URL, "--findings", &typed],
            QueueCheck::Stop(Stop::Changes),
        ),
        (&["verdict", "T-0001", "route", "approve"], QueueCheck::Forward),
        (&["pr", "diff", URL], QueueCheck::Resolve),
    ];
    for (args, check) in cases {
        assert_eq!(action(args).queue(), check, "{args:?}");
    }
}

/// A misspelt task, link or subject is refused as the command line is read, before any store is opened.
///
/// Break: take one of them as text, and its misspelling reaches the store.
#[test]
fn a_misspelt_task_or_link_is_no_command() {
    let cases: [(&[&str], &str); 7] = [
        (&["verdict", "t-0001", URL, "approve"], "not a task id"),
        (
            &["verdict", "T-0001", "http://github.com/o/r/pull/9", "approve"],
            "not a PR link, a release",
        ),
        (
            &["verdict", "T-0001", "release:one", "approve"],
            "not a PR link, a release",
        ),
        (&["take", "T-0001/..", "Core"], "not a task id"),
        (&["pr", "link", "T-1", URL], "not a task id"),
        (&["pr", "diff", "9"], "not a PR link"),
        (&["pr", "link", "T-0001", URL, "--branch", "b"], "--head <HEAD>"),
    ];
    for (args, why) in cases {
        let refused = Line::try_parse_from(["co"].iter().chain(args))
            .err()
            .map(|e| e.to_string());
        assert!(
            refused.as_ref().is_some_and(|said| said.contains(why)),
            "{args:?}: {refused:?}"
        );
    }
}

/// The open ask `id` of the member `local_<key>`, for a review of `pr`.
fn review_ask(id: &str, key: &str, pr: &str) -> Item {
    Item::Ask {
        id: id.parse::<MessageId>().expect("an id"),
        from: member_name(&format!("dry-{key}")),
        at: "2026-12-17T18:00:00+00:00".parse::<At>().expect("a moment"),
        review: Some(ReviewAsk {
            pr: pr.parse().expect("a pull request"),
            sender: format!("local_{key}"),
        }),
    }
}

/// The open ask `id` of the watcher, for a review of PR 9.
fn watcher_ask(id: &str) -> Item {
    Item::Ask {
        id: id.parse::<MessageId>().expect("an id"),
        from: member_name(WATCHER),
        at: "2026-12-17T18:00:00+00:00".parse::<At>().expect("a moment"),
        review: Some(ReviewAsk {
            pr: URL.parse().expect("a pull request"),
            sender: WATCHER.to_owned(),
        }),
    }
}

/// Breaks: leave the author's ask open, and the reviewer answers it by hand after its verdict; answer each ask that
/// names the PR, and the lead's question is closed by a verdict that does not answer it; answer the watcher, which reads
/// nothing; or answer an approve in words, which the daemon tells once the last one came.
#[test]
fn a_verdict_ends_the_author_s_ask_for_it_and_no_other() {
    for decision in ["approve", "changes"] {
        let desk = Desk::new();
        desk.sent.1.lock().expect("the queue").open = vec![
            review_ask("M-0011", "developer", URL),
            review_ask("M-0012", "team-lead", URL),
            review_ask("M-0013", "developer", &format!("https://github.com/{REPO}/pull/10")),
            watcher_ask("M-0014"),
        ];
        let printed = desk.judge("peer", &[decision]);
        let answer = Resolve::Re {
            item: "M-0011".parse::<MessageId>().expect("an id"),
            to: "local_developer".to_owned(),
            text: format!("{}: recorded: developer {decision} on {URL} at {HEAD}", desk.case.task),
            notice: true,
            ask: false,
            files: Vec::new(),
        };
        let queue = desk.sent.1.lock().expect("the queue");
        let ids = |ids: &[&str]| -> Vec<MessageId> { ids.iter().map(|id| id.parse().expect("an id")).collect() };
        let (resolved, taken) = match decision {
            "approve" => (vec![], ids(&["M-0011", "M-0014"])),
            _ => (vec![answer], ids(&["M-0014"])),
        };
        assert_eq!((&queue.resolved, &queue.taken), (&resolved, &taken), "{decision}");
        let watcher = SETTLED.replace("M-0011 from dry-developer", "M-0014 from co-watch");
        assert_eq!(settled(&printed), [SETTLED, &watcher], "{decision}");
    }
}

/// Breaks: ask after any approve; ask at the `changes` itself.
#[test]
fn an_approve_after_the_reviewers_own_changes_asks_the_author_for_a_note() {
    let desk = Desk::new();
    let mut texts = Vec::new();
    for (reviewer, decision) in [("team-lead", "approve"), ("peer", "changes"), ("peer", "approve")] {
        desk.sent.1.lock().expect("the queue").open = vec![review_ask("M-0011", "developer", URL)];
        desk.judge(reviewer, &[decision]);
        let answers = std::mem::take(&mut desk.sent.1.lock().expect("the queue").resolved);
        texts.extend(answers.into_iter().map(|answer| match answer {
            Resolve::Re { text, .. } => text.contains("Would one line have saved this round?"),
            other => panic!("{other:?}"),
        }));
    }
    assert_eq!(texts, [false, true], "the lead's approve is told by the daemon");
}

/// The line that says the developer's ask `M-0011` is answered.
const SETTLED: &str = "settled: ask M-0011 from dry-developer; if it asks more than this review, answer that too";

/// The asks `printed` says a verdict answered.
fn settled(printed: &str) -> Vec<&str> {
    printed.lines().filter(|line| line.starts_with("settled: ")).collect()
}

/// A `changes` at an earlier commit leaves the author's ask open, for the head has no review yet, and one at the head
/// answers it. Break: answer the ask whatever commit the verdict names.
#[test]
fn a_verdict_at_an_earlier_commit_leaves_the_author_s_ask_open() {
    let earlier = "b".repeat(40);
    let mut desk = Desk::new();
    desk.github.older.insert(URL.to_owned(), vec![commit_id(&earlier)]);
    desk.sent.1.lock().expect("the queue").open = vec![review_ask("M-0011", "developer", URL)];
    let printed = desk
        .verdict("peer", &[URL, "changes", "--sha", &earlier])
        .expect("recorded");
    assert!(printed.starts_with(&format!("recorded: developer changes on {URL} at {earlier}\n")));
    assert!(settled(&printed).is_empty(), "{printed}");
    assert!(desk.sent.1.lock().expect("the queue").resolved.is_empty());
    assert_eq!(settled(&desk.judge("peer", &["changes"])), [SETTLED]);
}

/// Breaks: tell the team lead alone, and the member that the row named goes on to begin it; leave the row as it is
/// without a moment in the settings, and nobody but that member ever takes it.
#[test]
fn who_a_taken_row_named_hears_who_took_it() {
    let desk = Desk::new();
    desk.case.hire("dev-9", "developer");
    desk.case.hire("dev-8", "developer");
    let plan = PLAN.replace("free (developer)", "dev-8");
    fs::write(desk.case.path("plan.md"), plan).expect("a plan");
    let take = || {
        let env = desk.env("dev-9");
        let mut out = Vec::new();
        let mut ctx = Context {
            company: co_cli::Company::new(&env, Build::at(&desk.build), SystemClock),
            out: &mut out,
        };
        ctx.run(action(&["take", &desk.case.task, "A"]))
    };
    take().expect_err("a row that waits for dev-8");
    assert_eq!(desk.inbox("dev-8"), Vec::<String>::new());

    let routing = desk.build.join("routing.toml");
    let shipped = fs::read_to_string(&routing).expect("the shipped table");
    fs::remove_file(&routing).expect("the link to it");
    let opened = format!("named_rows_free = \"2026-01-01T00:00:00+00:00\"\n{shipped}");
    fs::write(&routing, opened).expect("a table that opens such rows");
    assert_eq!(take().expect("the row"), ExitCode::SUCCESS);

    let told = format!("{}: dev-9 took row A.", desk.case.task);
    assert_eq!(desk.inbox("dev-8"), [format!("{told} It named you.")]);
    assert_eq!(desk.inbox("team-lead"), [told]);
}

/// Breaks: ask with no line in the routing table; ask of a row of 3 points; never ask; or ask again once it was said.
#[test]
fn whoever_takes_a_big_row_is_asked_whether_part_of_it_can_go_to_somebody_else() {
    let desk = Desk::new();
    let rows = ["Fee | 5", "Page | 5", "Docs | 3"].map(|row| {
        let (name, points) = row.split_once(" | ").expect("a row");
        format!("| {name}. its part | free (developer) | | {points} | open |\n")
    });
    let head = "| task | owner | after | points | state |\n|---|---|---|---|---|\n";
    desk.plans(&(head.to_owned() + &rows.concat()));
    let take = |name: &str, row: &[&str]| {
        desk.case.hire(name, "developer");
        let ran = desk.runs(name, &[&["take", desk.task()], row].concat());
        ran.err().map(|refused| refused.to_string())
    };
    assert_eq!(take("dev-7", &["Fee"]), None);
    desk.routes("asks_split = false", "asks_split = true");
    assert_eq!(take("dev-9", &["Docs"]), None);
    let asked = take("dev-8", &["Page"]).expect("a question");
    let command = format!("Run: `co take {} Page --whole \"<why>\"`", desk.task());
    assert_eq!(asked.lines().last(), Some(command.as_str()), "{asked}");
    assert_eq!(take("dev-8", &["Page", "--whole", "one mould"]), None);
}
