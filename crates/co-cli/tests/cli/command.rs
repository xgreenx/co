//! How a command meets its caller's queue, which the daemon names.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    ffi::OsString,
    fs::{
        self,
        OpenOptions,
    },
    io::Write,
    path::PathBuf,
    process::{
        self,
        ExitCode,
    },
    sync::mpsc::{
        self,
        Receiver,
    },
    thread,
    time::{
        Duration,
        Instant,
    },
};

use clap::{
    CommandFactory as _,
    Parser,
};
use co_cli::{
    Area,
    Checked,
    Cli,
    Command,
    Company,
    Context,
    about::About,
    cmd::self_merge::Hands,
    piped::{
        Output,
        Piped,
    },
};
use co_core::{
    At,
    Build,
    CLAUDE_CHILD,
    Env,
    MANAGER,
    PrOutside,
    Refusal,
    SECURITY_AUDITOR,
    SystemClock,
    TEAM_LEAD,
    TaskId,
    daemon::{
        Request,
        Route as _,
    },
};
use co_fixtures::{
    member_name,
    tasks::{
        TaskFolder,
        URL,
        linked,
        pull,
        session,
    },
};
use co_messages::{
    envelope::{
        Envelope,
        Message,
        MessageId,
        ReadRoute,
        Received,
        Sender,
        ShowRoute,
        Sort,
    },
    messages::{
        HoldWords as _,
        record::{
            MergeLine,
            Wake,
        },
    },
    queue::{
        Item,
        OpenRoute,
        QueueCheck,
        Stop,
    },
};
use co_review::own_piece::{
    ActOn,
    Does,
    GoesOn,
    Piece,
    Strange,
    StrangeRoute,
};
use co_store::{
    log::LogRow as _,
    roster::{
        Change,
        Except,
        FOLDER,
    },
    store::StoreError,
};
use serde::{
    Deserialize,
    de::IgnoredAny,
};
use tempfile::TempDir;

use crate::{
    ran::{
        Closed,
        short_home,
    },
    stand_in::{
        Answer,
        StandIn,
    },
};

/// How long a test waits for the fake daemon to be asked; a step that never asks fails the test rather than hang it.
const ASKED: Duration = Duration::from_secs(10);

/// A command that only says it ran, with the queue check `check`.
struct Step(QueueCheck);

impl Command for Step {
    fn queue(&self) -> QueueCheck {
        self.0
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        _checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        writeln!(ctx.out, "ran").map_err(|e| Refusal::new(e.to_string()))?;
        Ok(ExitCode::from(3))
    }
}

/// A command that acts on a row, and only says it ran.
struct Acts(QueueCheck);

impl Command for Acts {
    fn queue(&self) -> QueueCheck {
        self.0
    }

    fn acts_on(&self) -> Option<ActOn> {
        let task = "T-0001".parse().expect("a task");
        Some(ActOn::work().rows(&task, [&"Menu".to_owned()]))
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let step = Step(self.queue());
        checked.hand(ctx, step)
    }
}

/// Breaks: ask of forward steps alone, and a verdict that stops goes through from any chat; refuse an act whose chat can't come to
/// its row, or one that the daemon does not know a piece of.
#[test]
fn an_act_of_another_piece_does_not_run() {
    let strange = |stays: Option<&str>| Strange {
        to: Piece::Row("T-0001/Menu".parse().expect("a row")),
        does: Does::Work,
        stays: stays.map(str::to_owned),
    };
    for level in [QueueCheck::Forward, QueueCheck::Stop(Stop::Changes)] {
        for (told, runs) in [
            (Some(GoesOn::Here), true),
            (Some(GoesOn::Unknown), true),
            (Some(GoesOn::Elsewhere(strange(None))), false),
            (Some(GoesOn::Elsewhere(strange(Some("it is stuck")))), true),
            (None, true),
        ] {
            let case = Case::new("local_developer");
            let stand_in = StandIn {
                home: case.home.path(),
                tasks: case.folder.root(),
            };
            let answer = told.clone();
            stand_in.serve(move |asked: Request<IgnoredAny>| {
                match (asked.route.as_str(), &answer) {
                    (OpenRoute::NAME, _) => Answer::of(&Vec::<Item>::new()),
                    (StrangeRoute::NAME, Some(answer)) => Answer::of(answer),
                    (route, _) => Answer::refused(route),
                }
            });
            let ran = case.run(Acts(level));
            assert_eq!(ran.is_ok(), runs, "{level:?}, {told:?}: {ran:?}");
            if let Err(refused) = ran {
                let refused = refused.to_string();
                assert!(refused.contains("`co take T-0001 Menu`"), "{refused}");
            }
        }
    }
}

/// The store's log the notes go to.
const NOTES: &str = "reminders";
/// The refusal of a write by a command that only reads.
const READS_ONLY: &str = "this command only reads, so nothing writes through it.";

/// A command with the queue check `.0` that writes a line naming it to the store's [`NOTES`] log, through the store
/// its check opens.
struct Note(QueueCheck);

impl Command for Note {
    fn queue(&self) -> QueueCheck {
        self.0
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let line = format!("{:?}", self.0);
        ctx.company
            .store(&checked)?
            .log(NOTES, "note", |_| Ok::<_, StoreError>(vec![line.clone()]))
            .map_err(|e| Refusal::new(e.to_string()))?;
        Ok(ExitCode::SUCCESS)
    }
}

/// A hold that first runs `.0` through [`Context::run`], printing its refusal if any, then notes itself.
struct Around<C>(C);

impl<C: Command> Command for Around<C> {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Stop(Stop::Hold)
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        if let Err(refused) = ctx.run(self.0) {
            writeln!(ctx.out, "{refused}").map_err(|e| Refusal::new(e.to_string()))?;
        }
        ctx.company
            .store(&checked)?
            .log(NOTES, "note", |_| {
                Ok::<_, StoreError>(vec!["around".to_owned()])
            })
            .map_err(|e| Refusal::new(e.to_string()))?;
        Ok(ExitCode::SUCCESS)
    }
}

/// A command with the queue check `.0` that hands its own check to `.1`.
struct HandsCheck(QueueCheck, Step);

impl Command for HandsCheck {
    fn queue(&self) -> QueueCheck {
        self.0
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        checked.hand(ctx, self.1)
    }
}

/// A store of tasks, a home short enough for a socket path under it, and the session the environment names.
struct Case {
    folder: TaskFolder,
    home: TempDir,
    env: Env,
}

impl Case {
    fn new(session: &str) -> Case {
        let folder = TaskFolder::open();
        // A store in use: the first write of an empty one asks no daemon.
        fs::create_dir_all(folder.root().join("T-0001")).expect("the store's folder");
        let home = short_home();
        let env = Env(BTreeMap::from([
            (
                OsString::from("CO_STORE"),
                folder.root().as_os_str().to_owned(),
            ),
            (OsString::from("HOME"), home.path().as_os_str().to_owned()),
            (
                OsString::from("CLAUDE_CODE_HOST_SESSION_ID"),
                OsString::from(session),
            ),
        ]));
        Case { folder, home, env }
    }

    /// Runs `step` in this case's company: its exit code and what it printed, or its refusal.
    fn run(&self, step: impl Command) -> Result<(ExitCode, String), Refusal> {
        let (ran, out) = self.printed(step);
        ran.map(|code| (code, out))
    }

    /// Runs `step` as [`Case::run`]: its exit code or its refusal, and what it printed either way.
    fn printed(&self, step: impl Command) -> (Result<ExitCode, Refusal>, String) {
        let mut out = Vec::new();
        let ran = self.run_into(&mut out, step);
        (ran, String::from_utf8(out).expect("text"))
    }

    /// Runs `step` as [`Case::run`], printing into `out`.
    fn run_into(
        &self,
        out: &mut dyn Output,
        step: impl Command,
    ) -> Result<ExitCode, Refusal> {
        let mut ctx = Context {
            company: Company::new(&self.env, Build::compiled(), SystemClock),
            out,
        };
        ctx.run(step)
    }

    /// The lines the store's [`NOTES`] log holds.
    fn notes(&self) -> String {
        self.folder.store().read_log(NOTES).expect("the notes")
    }

    /// A daemon at the store's socket under this case's home that names `open` as the caller's queue and shows no
    /// message: the asks for the queue it read.
    fn daemon(&self, open: Vec<Item>) -> Receiver<Request<IgnoredAny>> {
        self.serve(move |_| open.clone())
    }

    /// A daemon as [`Case::daemon`], that answers each ask for the queue with what `open` says of its number from 1.
    fn serve(
        &self,
        mut open: impl FnMut(usize) -> Vec<Item> + Send + 'static,
    ) -> Receiver<Request<IgnoredAny>> {
        let stand_in = StandIn {
            home: self.home.path(),
            tasks: self.folder.root(),
        };
        let (asked, requests) = mpsc::channel();
        let mut ask = 0;
        stand_in.serve(move |request: Request<IgnoredAny>| {
            if request.route != OpenRoute::NAME {
                return Answer::refused("no such message");
            }
            ask += 1;
            asked.send(request).ok();
            Answer::of(&open(ask))
        });
        requests
    }
}

/// The refusal names an unread message the daemon does not show, and leaves out the ask, which holds no step. Break:
/// run a forward step without asking the daemon, and it runs past the message and the owed answer.
#[test]
fn a_forward_step_is_refused_while_its_caller_has_an_open_item() {
    let case = Case::new("local_developer");
    let daemon = case.daemon(vec![
        read_ask(),
        Item::Unread {
            id: "M-0002".parse::<MessageId>().expect("an id"),
            from: member_name("co-watch"),
            at: "2026-12-17T18:01:00+00:00".parse::<At>().expect("a moment"),
            wake: Wake::Now,
            quiet: false,
            landed: None,
        },
        learned("T-0042"),
    ]);
    let refused = case
        .run(Step(QueueCheck::Forward))
        .expect_err("an open queue");
    let request = daemon.recv_timeout(ASKED).expect("the daemon was asked");
    assert_eq!(request.route, "queue.open");
    assert_eq!(
        refused.to_string(),
        "your queue has 2 open item(s); resolve them first:\n\
         - unread M-0002 from co-watch at 2026-12-17T18:01:00+00:00: read it (co msg show M-0002)\n\
         - learned T-0042: say what you learned (co memory learned T-0042 <N-… or nothing>)"
    );
}

/// What the mailbox of [`a_refusal_prints_the_unread_message_and_marks_it_read`] is asked.
#[derive(Deserialize)]
#[serde(untagged)]
enum MailAsk {
    /// `msg.show`: the message.
    Show(MessageId),
    /// `msg.read`: the messages to mark.
    Read(Vec<MessageId>),
}

/// `text` as the ask `id` of `dev-2` to `dev-1`.
fn message(id: MessageId, text: &str) -> Message {
    Message {
        envelope: Envelope {
            id,
            sender: Sender::Member("local_peer".parse().expect("a session")),
            name: member_name("dev-2"),
            to: vec!["local_developer".parse().expect("a session")],
            address: "dev-1".to_owned(),
            kind: Sort::Ask,
            acts: Vec::new(),
            no_deadline: false,
            re: None,
            answer: false,
            meeting: None,
        },
        text: text.to_owned(),
    }
}

/// The refused step's message is an ask, so once read it stays in the queue and holds the next run back no more.
/// Break: name the message and print nothing, and its reader asks for it by hand; print it and name it nowhere, and one
/// whose output went into a file does not know of it; mark it read without the print, and
/// its text is lost; mark nothing, and the second run is refused as the first.
#[test]
fn a_refusal_prints_the_unread_message_and_marks_it_read() {
    let case = Case::new("local_developer");
    let id: MessageId = "M-0001".parse().expect("an id");
    let at: At = "2026-12-17T18:00:00+00:00".parse().expect("a moment");
    let message = Received {
        at,
        moved_from: None,
        message: message(id, "Stop: the base is wrong."),
        labels: vec!["dev-1".to_owned()],
    };
    let unread = Item::Unread {
        id,
        from: member_name("dev-2"),
        at,
        wake: Wake::Now,
        quiet: false,
        landed: None,
    };
    let stand_in = StandIn {
        home: case.home.path(),
        tasks: case.folder.root(),
    };
    let mut open = unread;
    stand_in.serve(move |request: Request<Option<MailAsk>>| {
        match (request.route.as_str(), request.ask) {
            (OpenRoute::NAME, None) => Answer::of(&[&open]),
            (ShowRoute::NAME, Some(MailAsk::Show(asked))) if asked == id => {
                Answer::of(&message)
            }
            (ReadRoute::NAME, Some(MailAsk::Read(ids))) if ids == [id] => {
                open = read_ask();
                Answer::of(&ids)
            }
            (route, _) => Answer::refused(route),
        }
    });

    let (ran, out) = case.printed(Step(QueueCheck::Forward));
    assert_eq!(
        ran.expect_err("an unread message").to_string(),
        "you had 1 unread message(s), printed with this refusal and now read: act on them, then run this again\n\
         - M-0001 from dev-2 at 2026-12-17T18:00:00+00:00: co msg show M-0001 prints it again"
    );
    assert!(out.starts_with("M-0001 from dev-2 "), "{out}");
    assert!(out.ends_with("\nStop: the base is wrong.\n"), "{out}");
    let (_, out) = case
        .run(Step(QueueCheck::Forward))
        .expect("the message was read");
    assert_eq!(out, "ran\n");
}

/// Break: mark the message once it was written, and the refusal calls read what nobody saw.
#[test]
fn a_message_shown_to_a_reader_that_left_still_holds_the_step() {
    let case = Case::new("local_developer");
    let id: MessageId = "M-0001".parse().expect("an id");
    let at: At = "2026-12-17T18:00:00+00:00".parse().expect("a moment");
    let shown = Received {
        at,
        moved_from: None,
        message: message(id, "Stop: the base is wrong."),
        labels: vec!["dev-1".to_owned()],
    };
    let mut open = vec![Item::Unread {
        id,
        from: member_name("dev-2"),
        at,
        wake: Wake::Now,
        quiet: false,
        landed: None,
    }];
    let stand_in = StandIn {
        home: case.home.path(),
        tasks: case.folder.root(),
    };
    stand_in.serve(move |request: Request<Option<MailAsk>>| {
        match (request.route.as_str(), request.ask) {
            (OpenRoute::NAME, None) => Answer::of(&open),
            (ShowRoute::NAME, Some(MailAsk::Show(_))) => Answer::of(&shown),
            (ReadRoute::NAME, Some(MailAsk::Read(ids))) => {
                open.clear();
                Answer::of(&ids)
            }
            (route, _) => Answer::refused(route),
        }
    });

    let mut gone = Piped::new(Closed);
    for _ in 0..2 {
        let refused = case
            .run_into(&mut gone, Step(QueueCheck::Forward))
            .expect_err("unread");
        assert!(!refused.to_string().contains("now read"), "{refused}");
    }
    assert!(
        case.run(Step(QueueCheck::Forward)).is_err(),
        "it comes again"
    );
    assert!(
        case.run(Step(QueueCheck::Forward)).is_ok(),
        "the message was read"
    );
}

/// A forward step on the pull request [`URL`].
struct Judging {
    /// The roles it heeds.
    heeds: Vec<&'static str>,
}

impl Command for Judging {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Forward
    }

    fn about(&self) -> Option<About> {
        Some(
            About::requests([&URL.parse().expect("a pull request")])
                .heeding(self.heeds.clone()),
        )
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        _checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        writeln!(ctx.out, "judged").map_err(|e| Refusal::new(e.to_string()))?;
        Ok(ExitCode::SUCCESS)
    }
}

/// Breaks: hold the step on each unread message; or run it over one about its own request, of which the reader hears
/// too late; or run a step that heeds a role over its holder's message; or run it without the print, and a message counts as read that nobody saw.
#[test]
fn a_step_on_a_request_goes_on_over_a_message_about_another() {
    let id: MessageId = "M-0001".parse().expect("an id");
    let at: At = "2026-12-17T18:00:00+00:00".parse().expect("a moment");
    let other = "https://github.com/acme/oven/pull/977 has a finding.";
    let own = format!("{URL} has a finding.");
    for (text, heeds, runs) in [
        (other, vec![], true),
        (other, vec![MANAGER], true),
        (other, vec![TEAM_LEAD], false),
        (own.as_str(), vec![], false),
    ] {
        let case = Case::new("local_developer");
        let lead = Change::Hired {
            at,
            session: "local_peer".to_owned(),
            name: "dev-2".to_owned(),
            role: TEAM_LEAD.to_owned(),
            harness: "claude".to_owned(),
        };
        let line = lead.line().expect("a line");
        let hired = |_: &_| Ok::<_, StoreError>(vec![line.clone()]);
        case.folder
            .store()
            .log(FOLDER, "staff", hired)
            .expect("the staff");
        let mut open = vec![Item::Unread {
            id,
            from: member_name("dev-2"),
            at,
            wake: Wake::Now,
            quiet: false,
            landed: None,
        }];
        let message = Received {
            at,
            moved_from: None,
            message: message(id, text),
            labels: vec!["dev-1".to_owned()],
        };
        let stand_in = StandIn {
            home: case.home.path(),
            tasks: case.folder.root(),
        };
        stand_in.serve(move |request: Request<Option<MailAsk>>| {
            match (request.route.as_str(), request.ask) {
                (OpenRoute::NAME, None) => Answer::of(&open),
                (ShowRoute::NAME, Some(MailAsk::Show(asked))) if asked == id => {
                    Answer::of(&message)
                }
                (ReadRoute::NAME, Some(MailAsk::Read(ids))) => {
                    open.clear();
                    Answer::of(&ids)
                }
                (route, _) => Answer::refused(route),
            }
        });
        let (ran, out) = case.printed(Judging { heeds });
        assert_eq!(ran.is_ok(), runs, "{out}");
        assert!(out.contains(text), "{out}");
        assert_eq!(out.ends_with("judged\n"), runs, "{out}");
    }
}

/// A step about `.0`.
struct On(About);

impl Command for On {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Forward
    }

    fn about(&self) -> Option<About> {
        Some(self.0.clone())
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        _checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        writeln!(ctx.out, "ran").map_err(|e| Refusal::new(e.to_string()))?;
        Ok(ExitCode::SUCCESS)
    }
}

/// Breaks: stop every step at the word of a stop; let a row go on that the stop does not name; take a member's text for
/// `co`'s own word; take the rows from the word, where the stop that stands says otherwise; or stop the review of a
/// request from outside the company, by its link or by its row, which the stop lets go on.
#[test]
fn a_row_that_the_owners_stop_lets_go_on_goes_on_over_its_word() {
    let id: MessageId = "M-0001".parse().expect("an id");
    let at: At = "2026-12-17T18:00:00+00:00".parse().expect("a moment");
    let theirs = "https://github.com/ada/engine/pull/7";
    let plan = format!(
        "| task | owner | files | state |\n|---|---|---|---|\n| Oven: its part | ada | a.rs | open |\n\
         | Theirs: the review of {theirs} | ada | review {theirs} | open |\n\
         | Mends: what {theirs} lacks | ada | b.rs | open |\n"
    );
    let peer = Sender::Member("local_peer".parse().expect("a session"));
    for (stands, told, sender, row, runs) in [
        (Some("Oven"), "Oven", Sender::Watcher, "Oven", true),
        (Some("Oven"), "Oven", Sender::Watcher, "Door", false),
        (Some("Oven"), "Oven", peer, "Oven", false),
        (Some("Door"), "Oven", Sender::Watcher, "Oven", false),
        (None, "Oven", Sender::Watcher, "Oven", false),
        (Some("Oven"), "Oven", Sender::Watcher, "Theirs", true),
        (Some("Oven"), "Oven", Sender::Watcher, "Mends", false),
        (Some("Oven"), "Oven", Sender::Watcher, theirs, true),
        (Some("Oven"), "Oven", Sender::Watcher, URL, false),
    ] {
        let case = Case::new("local_developer");
        let lead = session("local_lead");
        let task = case.folder.create("Brakes", &lead).id;
        fs::write(case.folder.root().join(&task).join("plan.md"), &plan).expect("a plan");
        let outside = PrOutside {
            url: pull(theirs),
            author: "hedy".to_owned(),
        };
        for body in [linked(theirs), linked(URL), outside.into()] {
            case.folder
                .append(&task, &lead, body, None)
                .expect("a write");
        }
        let only = |row: &str| Except::from([format!("{task}/{row}")]);
        if let Some(goes) = stands {
            let held = Change::Held {
                at,
                entry: "stop".to_owned(),
                words: "stop".to_owned(),
                except: only(goes),
            };
            let line = held.line().expect("a line");
            let held = |_: &_| Ok::<_, StoreError>(vec![line.clone()]);
            case.folder
                .store()
                .log(FOLDER, "staff", held)
                .expect("the staff");
        }
        let said = format!("{told} from {sender:?} for {row}, {stands:?}");
        let mut word = message(id, &only(told).held_but());
        word.envelope.sender = sender;
        let word = Received {
            at,
            moved_from: None,
            message: word,
            labels: vec!["dev-1".to_owned()],
        };
        let mut open = vec![Item::Unread {
            id,
            from: member_name("co-watch"),
            at,
            wake: Wake::Now,
            quiet: false,
            landed: None,
        }];
        let stand_in = StandIn {
            home: case.home.path(),
            tasks: case.folder.root(),
        };
        stand_in.serve(move |request: Request<Option<MailAsk>>| {
            match (request.route.as_str(), request.ask) {
                (OpenRoute::NAME, None) => Answer::of(&open),
                (ShowRoute::NAME, Some(MailAsk::Show(_))) => Answer::of(&word),
                (ReadRoute::NAME, Some(MailAsk::Read(ids))) => {
                    open.clear();
                    Answer::of(&ids)
                }
                (route, _) => Answer::refused(route),
            }
        });
        let about = match row.parse() {
            Ok(request) => About::requests([&request]),
            Err(_) => About::default()
                .rows([&row.to_owned()])
                .within(&task.parse().expect("a task")),
        };
        assert_eq!(case.printed(On(about)).0.is_ok(), runs, "{said}");
    }
}

/// An unread notice is shown, never waited on. Break: refuse on every open item, and the step waits for a read.
#[test]
fn a_forward_step_runs_over_an_unread_notice() {
    let case = Case::new("local_developer");
    let daemon = case.daemon(vec![Item::Unread {
        id: "M-0001".parse::<MessageId>().expect("an id"),
        from: member_name("co-watch"),
        at: "2026-12-17T18:00:00+00:00".parse::<At>().expect("a moment"),
        wake: Wake::Now,
        quiet: true,
        landed: None,
    }]);
    let (code, _) = case
        .run(Step(QueueCheck::Forward))
        .expect("a queue that holds no step");
    assert_eq!(code, ExitCode::from(3));
    let request = daemon.recv_timeout(ASKED).expect("the daemon was asked");
    assert_eq!(request.route, "queue.open");
}

/// A forward step that passes the owed answer on the task `.0`.
struct Passing(TaskId);

impl Command for Passing {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Forward
    }

    fn passes(&self, item: &Item) -> bool {
        matches!(item, Item::Learned { task } if *task == self.0)
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        _checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        writeln!(ctx.out, "passed {}", self.0)
            .map_err(|e| Refusal::new(e.to_string()))?;
        Ok(ExitCode::SUCCESS)
    }
}

/// The owed answer on the closed task `id`.
fn learned(id: &str) -> Item {
    Item::Learned {
        task: id.parse::<TaskId>().expect("a task id"),
    }
}

/// The ask `M-0001` of `dev-2`, which its reader has read.
fn read_ask() -> Item {
    Item::Ask {
        id: "M-0001".parse::<MessageId>().expect("an id"),
        from: member_name("dev-2"),
        at: "2026-12-17T18:00:00+00:00".parse::<At>().expect("a moment"),
        review: None,
        left: Vec::new(),
    }
}

/// Break: hold a step on an ask, and what its member read refuses its next command.
#[test]
fn a_forward_step_runs_over_an_ask_its_caller_read() {
    let case = Case::new("local_developer");
    case.daemon(vec![read_ask()]);
    let (_, out) = case
        .run(Step(QueueCheck::Forward))
        .expect("an ask that was read");
    assert_eq!(out, "ran\n");
}

/// Break: refuse on every open item, and a step waits on the one it passes; drop the check when a step passes one item,
/// and it runs past the others.
#[test]
fn a_forward_step_waits_on_every_open_item_but_those_it_passes() {
    let passed: TaskId = "T-0001".parse().expect("a task id");
    let case = Case::new("local_developer");
    case.daemon(vec![learned("T-0001")]);
    let (_, out) = case
        .run(Passing(passed.clone()))
        .expect("nothing else is open");
    assert_eq!(out, "passed T-0001\n");

    let case = Case::new("local_developer");
    case.daemon(vec![learned("T-0001"), learned("T-0002")]);
    let refused = case
        .run(Passing(passed))
        .expect_err("another answer is owed")
        .to_string();
    assert!(
        refused.starts_with("your queue has 1 open item(s);"),
        "{refused}"
    );
    assert!(refused.contains("- learned T-0002: "), "{refused}");
}

/// Breaks: go by the link alone, and a finding that names the number or the row is missed; go on over a message that names
/// nothing, and "stop, please" is; or go on over the owner's word or hold because it names another row.
#[test]
fn a_message_stops_a_step_that_it_may_be_about() {
    let id: MessageId = "M-0001".parse().expect("an id");
    let pr = "https://github.com/acme/oven/pull/12"
        .parse()
        .expect("a pull request");
    let about = About::requests([&pr]).rows([&"Oven. bake".to_owned()]);
    let stops = |text: &str| about.stopped_by(&message(id, text));
    let hold = Except::from(BTreeSet::from(["T-0001/Door".to_owned()])).held_but();
    for text in [
        "https://github.com/acme/oven/pull/12 has a finding, and https://github.com/acme/oven/pull/13 none",
        "https://github.com/acme/oven/pull/13 goes in before #12",
        "T-0001/Door is done, Oven is not",
        "please stop merging",
        hold.as_str(),
    ] {
        assert!(stops(text), "{text}");
    }
    for text in [
        "https://github.com/acme/oven/pull/13 has a finding",
        "T-0001/Door waits for you",
    ] {
        assert!(!stops(text), "{text}");
    }
    let mut word = message(id, "T-0001/Door waits for you");
    word.envelope.sender = Sender::Panel;
    assert!(about.stopped_by(&word));
}

/// Break: leave a command's request or row out, and it waits on each message; name one for a step on a whole task, and
/// that goes on over what may change it.
#[test]
fn a_command_says_which_request_and_row_it_is_about() {
    let about = |words: &str| {
        let words = ["co"].into_iter().chain(words.split(' '));
        Words::try_parse_from(words)
            .expect("a command")
            .area
            .about()
    };
    let pr = URL.parse().expect("a pull request");
    let one = About::requests([&pr]);
    let sha = "a".repeat(40);
    let line: MessageId = "M-0001".parse().expect("an id");
    let oven = "Oven".to_owned();
    let task: TaskId = "T-0001".parse().expect("a task");
    assert_eq!(
        about(&format!("verdict T-0001 {URL} approve --sha {sha}")),
        Some(one.clone())
    );
    assert_eq!(about("verdict T-0001 route approve"), None);
    let pass = |change: &str| about(&format!("pr pass {change} --file a.rs --because b"));
    assert_eq!(pass(URL), Some(one.clone()));
    assert_eq!(pass("C-0001"), None);
    let leads = [MANAGER, TEAM_LEAD, SECURITY_AUDITOR];
    let merge = one.clone().heeding(leads);
    assert_eq!(about(&format!("pr merge {URL} --at {sha}")), Some(merge));
    let merge = About::default().lines(&[line]).heeding(leads);
    assert_eq!(about("pr merge --re M-0001"), Some(merge));
    assert_eq!(
        about(&format!("pr link T-0001 {URL} --row Oven")),
        Some(one.rows([&oven]).within(&task))
    );
    let row = Some(About::default().rows([&oven]).within(&task));
    assert_eq!(about("take T-0001 Oven"), row);
    assert_eq!(about("take"), None);
    assert_eq!(about("plan row T-0001/Oven --set points=3"), row);
    assert_eq!(about("plan steps T-0001/Oven --done 1"), row);
    assert_eq!(
        about("plan T-0001 plan.md --body-file - --base-file plan.md"),
        None
    );
    assert_eq!(about("remind add 2026-12-30 bake"), Some(About::default()));
    assert_eq!(about("step T-0001 execution"), None);
}

/// Break: let a merge wait on what its merger learned, and a finished PR waits for a note; let it pass an unread
/// message, and one that says the PR must not merge is missed.
#[test]
fn a_merge_passes_its_merger_s_owed_answer_and_no_unread_message() {
    let unread = Item::Unread {
        id: "M-0002".parse().expect("an id"),
        from: member_name("dev-2"),
        at: "2026-12-17T18:01:00+00:00".parse().expect("a moment"),
        wake: Wake::Now,
        quiet: false,
        landed: None,
    };
    let owed = learned("T-0001");
    let passes = |words: &[&str], item: &Item| {
        let words = ["co", "pr"].iter().chain(words);
        let area = Words::try_parse_from(words).expect("a command").area;
        area.passes(item)
    };
    let merge = ["merge", "--re", "M-0001"];
    assert!(passes(&merge, &owed));
    assert!(!passes(&merge, &unread));
    assert!(
        !passes(&["tag", URL, "security"], &owed),
        "another step on a PR"
    );
}

/// A transcript that holds the message `M-0002`, whose answer the model has not written there yet.
struct Transcript(PathBuf);

impl Transcript {
    /// The model's line that answers it.
    const ANSWER: &str = "the answer\n";

    fn of(case: &Case) -> Transcript {
        let path = case.home.path().join("transcript.jsonl");
        fs::write(&path, "the message\n").expect("a transcript");
        Transcript(path)
    }

    fn append(&self, line: &str) {
        let mut file = OpenOptions::new()
            .append(true)
            .open(&self.0)
            .expect("the transcript");
        file.write_all(line.as_bytes()).expect("a line");
    }

    /// The caller's open items by the transcript: the message, until its answer is written.
    fn open(&self) -> Vec<Item> {
        match fs::read_to_string(&self.0)
            .expect("the transcript")
            .contains(Self::ANSWER)
        {
            true => Vec::new(),
            false => vec![self.landed()],
        }
    }

    fn landed(&self) -> Item {
        Item::Unread {
            id: "M-0002".parse::<MessageId>().expect("an id"),
            from: member_name("dev-2"),
            at: "2026-12-17T18:01:00+00:00".parse::<At>().expect("a moment"),
            wake: Wake::Now,
            quiet: false,
            landed: Some(self.0.clone()),
        }
    }
}

/// A deadline for the model's line, which a test waits out.
const ANSWERED: Duration = Duration::from_millis(100);

/// Claude Code writes the model's line after the call it holds has started. Break: refuse on the first look, and a step
/// is refused over a message the model has read; look only once more, and a line written later is missed.
#[test]
fn a_forward_step_waits_for_the_answer_to_the_messages_its_transcript_holds() {
    let case = Case::new("local_developer");
    let transcript = Transcript::of(&case);
    let (looked, twice) = mpsc::channel();
    let served = Transcript(transcript.0.clone());
    let daemon = case.serve(move |ask| {
        let open = served.open();
        if ask == 2 {
            looked.send(()).expect("the test appends");
        }
        open
    });
    let line = thread::spawn(move || {
        twice
            .recv_timeout(ASKED)
            .expect("the step looks again once it hears the transcript");
        transcript.append(Transcript::ANSWER);
    });
    let (_, out) = case
        .run(Step(QueueCheck::Forward))
        .expect("a step past its deadline is refused");
    assert_eq!(out, "ran\n");
    line.join().expect("the line was written");
    assert_eq!(daemon.try_iter().count(), 3);
}

/// Break: look again only at the transcript's next write, and a line written while the step subscribed is missed.
#[test]
fn a_line_written_before_a_forward_step_hears_its_transcript_is_seen() {
    let case = Case::new("local_developer");
    let transcript = Transcript::of(&case);
    let daemon = case.serve(move |_| {
        let open = transcript.open();
        transcript.append(Transcript::ANSWER);
        open
    });
    let (_, out) = case
        .run(Step(QueueCheck::Forward))
        .expect("a step past its deadline is refused");
    assert_eq!(out, "ran\n");
    assert_eq!(daemon.try_iter().count(), 2);
}

/// Break: run the step at the deadline, and it runs past a message that came during the model's answer.
#[test]
fn a_forward_step_whose_messages_stay_unanswered_is_refused_at_the_deadline() {
    let case = Case::new("local_developer");
    let transcript = Transcript::of(&case);
    let daemon = case.serve(move |_| transcript.open());
    let started = Instant::now();
    let refused = Context {
        company: Company::new(&case.env, Build::compiled(), SystemClock),
        out: &mut Vec::new(),
    }
    .run_within(Step(QueueCheck::Forward), ANSWERED)
    .expect_err("no answer")
    .to_string();
    assert!(refused.contains("- unread M-0002 from dev-2"), "{refused}");
    assert!(started.elapsed() >= ANSWERED, "{:?}", started.elapsed());
    assert_eq!(daemon.try_iter().count(), 2);
}

/// Break: wait while any message has landed, and an owed answer no line of the model's clears costs the step its deadline.
#[test]
fn a_forward_step_with_another_open_item_is_refused_at_once() {
    let case = Case::new("local_developer");
    let landed = Transcript::of(&case).landed();
    case.daemon(vec![landed, learned("T-0001")]);
    let refused = case
        .run(Step(QueueCheck::Forward))
        .expect_err("an owed answer")
        .to_string();
    assert!(
        refused.starts_with("your queue has 2 open item(s);"),
        "{refused}"
    );
}

/// Break: refuse every forward step, and the one with an empty queue does not run.
#[test]
fn a_forward_step_runs_once_its_caller_s_queue_is_empty() {
    let case = Case::new("local_developer");
    let daemon = case.daemon(Vec::new());
    let (code, out) = case.run(Step(QueueCheck::Forward)).expect("an empty queue");
    let request = daemon.recv_timeout(ASKED).expect("the daemon was asked");
    assert_eq!(request.route, "queue.open");
    assert_eq!(code, ExitCode::from(3));
    assert_eq!(out, "ran\n");
}

/// Break: let a forward step through when the daemon does not answer, and it runs with its queue unread.
#[test]
fn a_forward_step_whose_queue_the_daemon_cannot_name_is_refused() {
    let case = Case::new("local_developer");
    let refused = case.run(Step(QueueCheck::Forward)).expect_err("no daemon");
    assert_eq!(
        refused.to_string(),
        "cannot read your queue: co daemon not answering"
    );
}

/// Break: check the queue for every step, and a hold, a resolution and a read wait on a daemon that is not there.
#[test]
fn a_stop_a_resolution_and_a_read_run_without_the_daemon() {
    let case = Case::new("local_developer");
    for check in [
        QueueCheck::Stop(Stop::Hold),
        QueueCheck::Resolve,
        QueueCheck::Upkeep,
        QueueCheck::Read,
    ] {
        let (code, out) = case.run(Step(check)).expect("no queue check");
        assert_eq!(code, ExitCode::from(3), "{check:?}");
        assert_eq!(out, "ran\n", "{check:?}");
    }
}

/// Break: hand `Read` the store to write, and a forward body behind a read writes.
#[test]
fn a_read_gets_no_store_to_write() {
    let case = Case::new("local_developer");
    let refused = case
        .run(Note(QueueCheck::Read))
        .expect_err("a read writes nothing");
    assert_eq!(refused.to_string(), READS_ONLY);
    assert_eq!(case.notes(), "");
}

/// Break: hand a stop or a resolution the store open to read, and `co task keep-back` or `co resolve` cannot write.
#[test]
fn a_stop_and_a_resolution_write() {
    let case = Case::new("local_developer");
    for check in [
        QueueCheck::Stop(Stop::Block),
        QueueCheck::Resolve,
        QueueCheck::Upkeep,
    ] {
        let (code, _) = case.run(Note(check)).expect("a write");
        assert_eq!(code, ExitCode::SUCCESS, "{check:?}");
    }
    assert_eq!(case.notes(), "Stop(Block)\nResolve\nUpkeep\n");
}

/// Break: let the writable store be a read's already open, and the hold's write is refused.
#[test]
fn a_hold_that_runs_a_read_inside_it_still_writes() {
    let case = Case::new("local_developer");
    let (_, out) = case.run(Around(Note(QueueCheck::Read))).expect("the hold");
    assert_eq!(out, format!("{}\n", READS_ONLY));
    assert_eq!(case.notes(), "around\n");
}

/// Break: hand a read the store a stop already opened, and the read writes through it.
#[test]
fn a_read_after_a_write_in_one_call_is_still_refused() {
    let case = Case::new("local_developer");
    let mut out = Vec::new();
    let mut ctx = Context {
        company: Company::new(&case.env, Build::compiled(), SystemClock),
        out: &mut out,
    };
    let code = ctx
        .run(Note(QueueCheck::Stop(Stop::Hold)))
        .expect("the stop writes");
    assert_eq!(code, ExitCode::SUCCESS);
    let refused = ctx.run(Note(QueueCheck::Read)).expect_err("the read");
    assert_eq!(refused.to_string(), READS_ONLY);
    assert_eq!(case.notes(), "Stop(Hold)\n");
}

/// Break: let `hand` pass a check on at any level, and a stop's body runs a forward step past its caller's queue.
#[test]
fn a_stop_s_check_runs_no_forward_step() {
    let case = Case::new("local_developer");
    for check in [
        QueueCheck::Stop(Stop::Hold),
        QueueCheck::Resolve,
        QueueCheck::Upkeep,
        QueueCheck::Read,
    ] {
        let refused = case
            .run(HandsCheck(check, Step(QueueCheck::Forward)))
            .expect_err("another level");
        assert_eq!(
            refused.to_string(),
            format!(
                "a command checked as {check:?} cannot run one that declares Forward"
            )
        );
    }
}

/// Break: check the queue again in `hand`, and the daemon is asked twice.
#[test]
fn a_check_handed_at_its_own_level_runs_the_part_once_checked() {
    let case = Case::new("local_developer");
    let daemon = case.daemon(Vec::new());
    let (code, out) = case
        .run(HandsCheck(QueueCheck::Forward, Step(QueueCheck::Forward)))
        .expect("one check");
    assert_eq!(
        daemon.recv_timeout(ASKED).expect("an ask").route,
        "queue.open"
    );
    assert!(daemon.try_recv().is_err(), "one ask");
    assert_eq!(code, ExitCode::from(3));
    assert_eq!(out, "ran\n");
}

/// `co` words as the binary parses them.
#[derive(Parser)]
struct Words {
    #[command(subcommand)]
    area: Area,
}

/// The commands of a command line, each by its words.
trait Paths {
    /// Every command that has none under it.
    fn paths(&self) -> Vec<String>;
    /// The command `words` name, their first the program's.
    fn path(&self, words: &[&str]) -> String;
}

impl Paths for clap::Command {
    fn paths(&self) -> Vec<String> {
        let under = |command: &clap::Command| -> Vec<String> {
            let name = command.get_name();
            match command.has_subcommands() {
                true => command
                    .paths()
                    .iter()
                    .map(|path| format!("{name} {path}"))
                    .collect(),
                false => vec![name.to_owned()],
            }
        };
        self.get_subcommands().flat_map(under).collect()
    }

    fn path(&self, words: &[&str]) -> String {
        let mut at = self;
        let mut path = Vec::new();
        for word in &words[1..] {
            let Some(under) = at.find_subcommand(word) else {
                break
            };
            path.push(*word);
            at = under;
        }
        path.join(" ")
    }
}

/// Each command meets the queue as its own `queue` says. Whatever answers or hands on an ask resolves it; what reads, a
/// hook, and a server launchd starts never wait on one; a write to the store or the ledger is a forward step. Break:
/// answer `Forward` for `msg send`, `memory learned`, the daemon or `staff card`, or `Read` for `decision add` or
/// `task move`; or take a row away, and its command is named as having none. Whoever adds one that names a row or a request says
/// here whether any chat may run it.
#[test]
fn each_command_meets_the_queue_as_it_says() {
    let mut met = BTreeSet::new();
    let (mut acts, mut any_chat) = (BTreeSet::new(), BTreeSet::new());
    let table = [
        (
            QueueCheck::Upkeep,
            &["task repository own", "publish"] as &[&str],
        ),
        (
            QueueCheck::Resolve,
            &[
                "task needed T-0001 --unsure",
                "staff card --hook",
                "msg send dev-2 --body-file -",
                "msg hand M-0001 dev-2 --body-file -",
                "msg park M-0001 --until M-0002 --reason later",
                "msg taken M-0001",
                "slack say S-0007 --body-file -",
                "slack done S-0007",
                "slack drop S-0007",
                "slack forget https://acme.slack.com/archives/C0TEAM/p1766000001000100",
                "resolve T-0001 B-1 done",
                "answer Q-0001 yes",
                "memory learned T-0001 nothing",
                "memory read N-0001",
                "memory propose --body-file -",
                "pr diff https://github.com/ada/company/pull/9",
                "pr reply https://github.com/ada/company/pull/9",
                "pr theirs",
                "pr theirs https://github.com/ada/company/pull/9",
                "pr words https://github.com/ada/company/pull/9",
                "pr first oven --because w",
                "pr apart oven --because w",
                "pr says https://github.com/ada/company/pull/9 --waits w",
                "change take",
                "change take C-0001",
                "pr take",
                "pr take https://github.com/ada/company/pull/9",
                "pr leave https://github.com/ada/company/pull/9",
                "change leave C-0001",
                "wait add ask --recommend yes",
                "wait edit 1 --why because",
                "wait done 1",
                "page take-new",
                "page add K7P4-Q2MX",
                "page take-off 1",
                "page close",
                "page reopen",
            ][..],
        ),
        (
            QueueCheck::Read,
            &[
                "check --at HEAD --not-read",
                "version back",
                "msg inbox",
                "msg list --with dev-2 word",
                "msg unread",
                "msg show M-0001",
                "msg prompt",
                "msg shortened c-1 --before 300001 --after 40000",
                "msg relaid c-1",
                "msg read M-0001",
                "msg wait",
                "wait list",
                "wait show 1",
                "word show W-0001",
                "callers lints",
                "callers of",
                "callers tests",
                "callers traces",
                "callers unsorted acme/station starts.toml --importance gate",
                "callers uses",
                "callers keep /tmp/index.scip 0123456789abcdef0123456789abcdef01234567",
                "callers make /tmp/kept 0123456789abcdef0123456789abcdef01234567 /tmp/index.json",
                "code start",
                "disk",
                "disk --stays",
                "disk --give-back",
                "disk --finished",
                "disk --free",
                "disk --free .cargo/registry/src",
                "docker",
                "docker hold T-0001 --because tests --for 20m",
                "docker extend T-0001",
                "docker done T-0001",
                "docker run --rm postgres:18",
                "action",
                "action T-0001/Row",
                "action --all",
                "next",
                "github",
                "github --day",
                "webhook",
                "hook stop",
                "hook post",
                "hook failed",
                "hook bring",
                "hook brought",
                "hook prompt",
                "hook write",
                "hook compact",
                "hook triggers --transcript a.jsonl",
                "hook settings",
                "hook clones",
                "gh-app git-credential get",
                "gh-app gh pr comment 1 --body b",
                "git -- -C clone push origin main",
                "git-ssh -- git@host git-upload-pack",
                "timeout 30 gh pr merge 1",
                "server check",
                "server picked AAAA cargo",
                "server prepare ubuntu@192.0.2.7",
                "server run --memory 40",
                "claude -p hi",
                "shims",
                "names push origin",
                "names text",
                "names tree .",
                "cut",
                "init",
                "start developer --name dev-1 -- /usr/bin/true",
                "daemon",
                "page",
                "page list",
                "page door",
                "page secret mail",
                "slack --door slack.sock",
                "slack key",
                "update",
                "update fetch 0.2.0 0123456789abcdef0123456789abcdef01234567 co",
                "update duties co",
                "update try co",
                "update samples folder",
                "commands",
                "free-functions",
                "carried-clippy",
                "settings",
                "settings acts folder",
                "settings check folder",
                "settings lay folder",
                "settings project folder",
                "settings stamp folder",
                "settings web folder",
                "lock check",
                "lock off",
                "lock on",
                "aws session test",
                "staff card",
                "staff list --json",
                "staff overview",
                "harness run dev-2",
                "harness usage",
                "harness cli dev-2 -- login",
                "task list",
                "order",
                "order T-0001",
                "order --all",
                "task show T-0001",
                "task quiet",
                "costs",
                "task copy trial",
                "queue",
                "recall release",
                "needs",
                "unreleased",
                "findings known",
                "findings known ada/company --since 2026-12-31 --weeks",
                "decision list T-0001",
                "gripes",
                "gripes --all",
                "decision show P-0001",
                "pr state https://github.com/ada/company/pull/9",
                "self-merge try https://github.com/ada/company/pull/9",
                "self-merge list",
                "self-merge hand",
                "roles hook",
                "roles sync",
                "roles card",
                "roles release --task T-0001",
                "roles gen",
                "roles check",
                "roles show agents/developer.md",
                "roles brief developer --task T-0001 --name dev --pin 0123456789abcdef0123456789abcdef01234567",
                "roles review https://github.com/ada/company/pull/9 --name peer --pin 0123456789abcdef0123456789abcdef01234567",
                "knowledge check",
                "knowledge pairs",
                "knowledge load",
                "usage --json",
                "prs --json",
                "run add -- cargo test",
                "run hand ./vendor.sh",
                "run list",
                "run show 1",
                "run out 1 --because answered",
                "run mend 1",
                "run hold --front measurement --because quiet",
                "run anew ada/engine --request 7",
                "run turn 1",
                "run again https://github.com/ada/company/actions/runs/7",
                "run stop --re M-0002",
                "run call --program 0123456789abcdef0123456789abcdef01234567",
                "agent",
                "research new wallet",
                "research run wallet --arms today,new-way --cases better-known",
                "research show wallet",
                "memory fit",
                "memory look",
                "memory near oven",
                "memory encode",
                "memory on dev-1",
                "memory off",
                "slack look --git git shelf.json",
                "slack ask --file questions.toml",
                "slack thread S-0007",
                "yes https://github.com/ada/company/pull/9 --sha 0123456789abcdef0123456789abcdef01234567",
            ][..],
        ),
        (
            QueueCheck::Forward,
            &[
                "page live",
                "pr pass https://github.com/ada/company/pull/9 --file a/b.rs --because r",
                "version 0.3.0",
                "tell T-0001 --body-file -",
                "task move T-0001 now",
                "task title T-0001 Postcards",
                "order set --file - --base none",
                "order unset T-0001/Menu --base 1",
                "task release T-0001",
                "task repos T-0001 add a/b",
                "task merges T-0001 off",
                "task new Postcards --repo a/b",
                "task new Postcards --repo a/b --slack S-0007",
                "task new Postcards --repo a/b --slack S-0007 --into T-0001 --row Menu",
                "task thread T-0001/Menu",
                "assign T-0001 team-lead local_x --name x",
                "take T-0001 Core",
                "point T-0001 Core 'P-0001.1=as asked'",
                "finish T-0001 Core",
                "look fails T-0001 Core w",
                "look later T-0001 Core w",
                "look built T-0001 Core T-0001/Menu",
                "shape ask T-0001 Core --body-file s.md",
                "shape taken T-0001 Core",
                "shape not T-0001 Core w",
                "summary T-0001 Core --body-file s.md",
                "leave T-0001/Core w --why r --done d --left l --tried t --known k --changes c --no-clone",
                "unassign T-0001 local_x",
                "handover local_x local_y",
                "plan T-0001 plan.md --body-file - --base-file a.md",
                "plan row T-0001/Menu --set points=3",
                "plan steps T-0001/Menu --done 1",
                "plan split T-0001/Menu",
                "route T-0001",
                "step T-0001 execution",
                "verdict T-0001 https://github.com/ada/company/pull/9 approve --body-file -",
                "decision add --said 2026-12-18 --source a.md:1 --settles s --words w",
                "decision fix P-0001 --said 2026-12-18",
                "decision sort P-0001",
                "decision end P-0001 --why w",
                "decision work P-0001 --feature none",
                "decision word P-0001 --otherwise nothing",
                "decision confirm P-0001",
                "decision confirm .tasks/T-0001/intake.md:1",
                "decision tie --dry-run",
                "decision none .tasks/T-0001/intake.md:1 --because question",
                "remind add 2026-12-19 ask",
                "remind move R-0001 2026-12-20",
                "remind done R-0001",
                "note recheck N-0001 --because w",
                "note end N-0001 --why wrong --because w",
                "findings known --row",
                "note moment N-0001 --body-file - --save",
                "gripe slow --lost 40m --row T-0001/Menu --same G-0001",
                "gripes end G-0001 --no w",
                "staff hire local_a1 developer --name dev-1",
                "staff fire dev-1",
                "staff persona dev-1 --body-file -",
                "research agree wallet --dollars 1",
                "staff quiet on",
                "staff rest dev-1 --because w",
                "staff size small",
                "pr design T-0001/Menu --role security-auditor",
                "change open T-0001 --body-file -",
                "change merge C-0001",
                "pr link T-0001 https://github.com/ada/company/pull/9",
                "pr hand https://github.com/ada/company/pull/9",
                "pr join https://github.com/ada/company/pull/9",
                "pr merge https://github.com/ada/company/pull/9 --at 0123456789abcdef0123456789abcdef01234567",
                "pr merge --re M-0001 M-0002",
                "pr push push:ada/company@fix --sha 0123456789abcdef0123456789abcdef01234567 --from .",
                "pr tag https://github.com/ada/company/pull/9 security",
                "pr tag https://github.com/ada/company/pull/9 security --off",
                "pr helped https://github.com/ada/company/pull/9 mended --took 10m",
                "pr hand-up https://github.com/ada/company/pull/9 why",
                "pr unhold https://github.com/ada/company/pull/9",
                "pr unhold https://github.com/ada/company/pull/9 --yes M-0012",
                "self-merge on",
            ][..],
        ),
        (QueueCheck::Stop(Stop::Gate), &["msg gate on"][..]),
        (
            QueueCheck::Stop(Stop::Block),
            &["block T-0001 w --why r", "ask T-0001 w --why r"][..],
        ),
        (
            QueueCheck::Stop(Stop::Changes),
            &[
                "verdict T-0001 https://github.com/ada/company/pull/9 changes --body-file -",
            ][..],
        ),
        (
            QueueCheck::Stop(Stop::Hold),
            &[
                "staff hold --body-file -",
                "staff let T-0001/Row --decision P-0001",
                "staff lift --body-file -",
                "pr hold https://github.com/ada/company/pull/9 --reason r",
                "pr hold https://github.com/ada/company/pull/9 --reason r --finding",
                "pr hold https://github.com/ada/company/pull/9 --reason r --for M-0012",
                "self-merge off",
                "task keep-back T-0001",
            ][..],
        ),
    ];
    for (check, lines) in table {
        for line in lines {
            let typed = shlex::split(line).expect("its quotes are closed");
            let words: Vec<&str> = ["co"]
                .into_iter()
                .chain(typed.iter().map(String::as_str))
                .collect();
            let parsed =
                Words::try_parse_from(&words).unwrap_or_else(|e| panic!("{line}: {e}"));
            assert_eq!(parsed.area.queue(), check, "{line}");
            if parsed.area.acts_on().is_some() {
                acts.insert(Words::command().path(&words));
            } else if parsed.area.about().is_some() {
                any_chat.insert(Words::command().path(&words));
            }
            met.insert(Words::command().path(&words));
        }
    }
    let unmet: Vec<String> = Words::command()
        .paths()
        .into_iter()
        .filter(|path| !met.contains(path))
        .collect();
    assert_eq!(
        unmet,
        Vec::<String>::new(),
        "commands the table has no row of"
    );
    let named = |names: &[&str]| -> BTreeSet<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    };
    let held = ["change open", "finish", "pr hand", "pr link", "verdict"];
    assert_eq!(acts, named(&held), "what the chat of its piece alone does");
    let free = [
        "decision add",
        "decision confirm",
        "decision end",
        "decision fix",
        "decision list",
        "decision none",
        "decision show",
        "decision sort",
        "decision tie",
        "decision word",
        "decision work",
        "gripe",
        "gripes",
        "gripes end",
        "look built",
        "look fails",
        "look later",
        "needs",
        "note end",
        "note moment",
        "note recheck",
        "plan row",
        "plan split",
        "plan steps",
        "point",
        "pr design",
        "pr hand-up",
        "pr helped",
        "pr join",
        "pr merge",
        "pr pass",
        "pr says",
        "pr tag",
        "pr unhold",
        "recall",
        "remind add",
        "remind done",
        "remind move",
        "shape ask",
        "shape not",
        "shape taken",
        "summary",
        "take",
    ];
    assert_eq!(
        any_chat,
        named(&free),
        "what any chat does for a row or a request"
    );
}

/// Break: start it all the same, and a session writes what decides which approvals count.
#[test]
fn a_session_starts_no_daemon_of_the_company() {
    let ran = process::Command::new(env!("CARGO_BIN_EXE_co"))
        .arg("daemon")
        .env(CLAUDE_CHILD, "1")
        .env("HOME", short_home().path())
        .output()
        .expect("co runs");
    let said = String::from_utf8_lossy(&ran.stderr);
    assert!(
        !ran.status.success()
            && said.contains(
                "launchd or a terminal of your own starts the company's daemon"
            ),
        "{said}"
    );
}

/// Break: time a command that waits, serves or starts another, and a longer build reads as a slower co.
#[test]
fn a_command_that_waits_is_not_timed() {
    let waits = |line: &str| {
        let words = ["co"].into_iter().chain(line.split(' '));
        let words = words.map(OsString::from).collect();
        let (cli, _) = Cli::of(words, Some(&Build::at("/nowhere"))).expect("a command");
        cli.waits()
    };
    for line in [
        "timeout 30 gh pr merge 1",
        "claude -p hi",
        "daemon",
        "page",
        "update",
        "version 0.3.0",
        "cargo +nightly fmt --check",
        "run turn 1",
        "run call --program 0123456789abcdef0123456789abcdef01234567",
        "agent",
        "webhook",
        "msg wait",
        "slack --door slack.sock",
    ] {
        assert!(waits(line), "{line}");
    }
    for line in [
        "next",
        "costs",
        "msg inbox",
        "msg send dev-2 --body-file -",
        "hook stop",
        "run add -- cargo test",
        "wait list",
    ] {
        assert!(!waits(line), "{line}");
    }
}

/// Each command `co self-merge hand` prints for the lines a person merges is one the program reads, and names those
/// lines. Break: print the ids without `--re`.
#[test]
fn the_merges_a_person_is_handed_are_commands_that_parse()
-> Result<(), Box<dyn std::error::Error>> {
    let line = |id: &str, n: u32| -> Result<MergeLine, Box<dyn std::error::Error>> {
        Ok(MergeLine {
            id: id.parse()?,
            by: "local_developer".to_owned(),
            pr: format!("https://github.com/ada/company/pull/{n}").parse()?,
            sha: "0123456789abcdef0123456789abcdef01234567".to_owned(),
            tested_on: None,
            unnamed: None,
            by_itself: None,
            what: None,
        })
    };
    let hands = Hands {
        ready: vec![
            (line("M-0001", 1)?, "w".to_owned()),
            (line("M-0002", 2)?, "w".to_owned()),
        ],
        read: vec![(line("M-0003", 3)?, "w".to_owned())],
        decided: vec![(line("M-0005", 5)?, "w".to_owned(), "P-0007".parse()?)],
        missing: vec![(line("M-0004", 4)?, "w".to_owned())],
    };
    let printed = hands.to_string();
    let mut named = Vec::new();
    for command in printed.lines().filter(|line| line.starts_with("co ")) {
        let parsed = Words::try_parse_from(command.split(' '))
            .unwrap_or_else(|e| panic!("{command}: {e}"));
        assert_eq!(parsed.area.queue(), QueueCheck::Forward, "{command}");
        assert!(command.starts_with("co pr merge --re "), "{command}");
        named.extend(
            command
                .split(' ')
                .filter(|word| word.starts_with("M-"))
                .map(str::to_owned),
        );
    }
    assert_eq!(named, ["M-0001", "M-0002", "M-0003", "M-0005"], "{printed}");
    let decided = "co pr merge --re M-0005 --decision P-0007";
    assert!(printed.lines().any(|line| line == decided), "{printed}");
    Ok(())
}

/// A day, a place or a commit that does not read, and a pin with no task to keep it, are refused as the command line is
/// read. Break: take one of them as text, and it reaches the ledger or the checkout.
#[test]
fn a_misspelt_day_place_or_pin_is_no_command() {
    for (line, why) in [
        (
            "decision add --said today --source a.md:1 --settles s --words w",
            "no date or time",
        ),
        (
            "decision add --said 2026-12-18 --source a.md --settles s --words w",
            "no file:line",
        ),
        ("remind add tomorrow ask", "invalid value 'tomorrow'"),
        (
            "roles brief developer --task T-0001 --name dev --pin 0a1b2c3",
            "a full 40-character company commit",
        ),
        (
            "roles show agents/developer.md --personality 0a1b2c3",
            "invalid value '0a1b2c3'",
        ),
        (
            "roles sync --pin 0123456789abcdef0123456789abcdef01234567",
            "--task <TASK>",
        ),
    ] {
        let refused = Words::try_parse_from(["co"].into_iter().chain(line.split(' ')));
        let said = refused.err().map(|e| e.to_string());
        assert!(
            said.as_ref().is_some_and(|said| said.contains(why)),
            "{line}: {said:?}"
        );
    }
}
