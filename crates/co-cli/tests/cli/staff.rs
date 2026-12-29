//! `co staff card` over a task folder: the manager's whole text, kept in `tests/staff/` with `OWNER` for the owner's
//! name, and the lines a member's card starts with.

use co_cli::cmd::{
    ledger::{
        Office,
        Pen,
        decision::{
            Added,
            DecisionAdd,
            ReachFlags,
            Replaces,
        },
    },
    staff::{
        CardArgs,
        CardText,
        Desk,
        Stands,
        Start,
        StartInput,
        overview::{
            Overview,
            Part,
        },
    },
};
use co_core::{
    At,
    Blocker,
    Config,
    Every,
    ForWhom,
    Home,
    HookRoom,
    Joined,
    MANAGER,
    Refusal,
    TEAM_LEAD,
    TaskId,
    company::{
        OWNER,
        OWNER_WORD,
    },
};
use co_fixtures::{
    company_session,
    member_name,
    tasks::{
        TaskFolder,
        session,
        step,
    },
};
use co_messages::{
    messages::record::Wake,
    queue::Item,
};
use co_review::{
    fresh::FreshStart,
    new_features::Touches,
};
use co_staff::{
    card::Pinned,
    doorbell::Doorbell,
};
use co_store::{
    log::LogRow as _,
    raised::{
        self,
        Raised,
        RaisedId,
        TaskQuestions,
    },
    roster::{
        Began,
        Change,
        FOLDER,
        Roster,
        Session,
    },
    store::CURRENT,
    task::Step,
};
use std::{
    cell::Cell,
    error::Error,
    fs::{
        self,
        File,
    },
    os::unix::fs::PermissionsExt,
    path::Path,
    slice,
    time::{
        Duration,
        SystemTime,
    },
};

use crate::msg::Scripted;

type Outcome = Result<(), Box<dyn Error>>;

/// The moment the card is read at.
const NOW: &str = "2026-12-18T03:00:00+00:00";
/// The main head a member's card pins.
const PIN: &str = "0123456789abcdef0123456789abcdef01234567";
/// The `co` each card names.
const CO: &str = "/opt/co/bin/co";

/// The daemon's `msg.stands` and the session's open items as a test sets them, counting how often the card asks the
/// first.
struct Said {
    answer: Result<Option<String>, String>,
    items: Result<Vec<Item>, String>,
    decided: Result<Option<String>, String>,
    questions: Result<TaskQuestions, String>,
    overview: Result<Overview, String>,
    asked: Cell<u32>,
}

impl Stands for Said {
    fn line(&self) -> Result<Option<String>, Refusal> {
        self.asked.set(self.asked.get() + 1);
        self.answer.clone().map_err(Refusal::new)
    }

    fn items(&self) -> Result<Vec<Item>, Refusal> {
        self.items.clone().map_err(Refusal::new)
    }

    fn questions(&self, _: &[TaskId]) -> Result<TaskQuestions, Refusal> {
        self.questions.clone().map_err(Refusal::new)
    }

    fn decided(&self, _: HookRoom) -> Result<Option<String>, Refusal> {
        self.decided.clone().map_err(Refusal::new)
    }

    fn overview(&self) -> Result<Overview, Refusal> {
        self.overview.clone().map_err(Refusal::new)
    }
}

/// The staffed task folder, an empty home, which holds no live session and no transcript, and the daemon's word on a
/// person's stop.
struct Hall {
    folder: TaskFolder,
    task: String,
    home: Home,
    daemon: Said,
}

impl Hall {
    fn open() -> Hall {
        let folder = TaskFolder::open();
        let task = folder.staffed().id;
        let home = Home::at(folder.root().join("home"));
        let daemon = Said {
            answer: Ok(None),
            items: Ok(Vec::new()),
            decided: Ok(None),
            questions: Ok(TaskQuestions::default()),
            overview: Ok(Overview::default()),
            asked: Cell::new(0),
        };
        Hall {
            folder,
            task,
            home,
            daemon,
        }
    }

    /// The hall whose daemon answers `msg.stands` with `answer`.
    fn saying(self, answer: Result<Option<&str>, &str>) -> Hall {
        let daemon = Said {
            answer: answer
                .map(|line| line.map(str::to_owned))
                .map_err(str::to_owned),
            items: Ok(Vec::new()),
            decided: Ok(None),
            questions: Ok(TaskQuestions::default()),
            overview: Ok(Overview::default()),
            asked: Cell::new(0),
        };
        Hall { daemon, ..self }
    }

    /// The developer hired on the staff at `at`.
    fn hire(&self, at: At) -> Outcome {
        self.hire_as("dev-1", "developer", at)
    }

    /// The session `local_<role>` hired on the staff as `name` at `at`.
    fn hire_as(&self, name: &str, role: &str, at: At) -> Outcome {
        let hired = Change::Hired {
            at,
            session: format!("local_{role}"),
            name: name.into(),
            role: role.into(),
            harness: "claude".into(),
        };
        self.staff(hired, "staff hire")
    }

    /// What `co staff card` prints for the session `key` and whether it is a standing member's, or its refusal.
    fn card(&self, key: &str, hook: bool) -> Result<CardText, Refusal> {
        self.card_of(&session(&format!("local_{key}")), hook)
    }

    /// What `co staff card` prints for `session` and whether it is a standing member's, or its refusal.
    fn card_of(&self, session: &Session, hook: bool) -> Result<CardText, Refusal> {
        self.started(session, hook, Start::Same)
    }

    /// As [`Hall::card_of`], for a start of the session that changed `start`.
    fn started(
        &self,
        session: &Session,
        hook: bool,
        start: Start,
    ) -> Result<CardText, Refusal> {
        self.begun(session, hook, (start, false))
    }

    /// As [`Hall::started`], for a conversation that `began_empty` or not.
    fn begun(
        &self,
        session: &Session,
        hook: bool,
        (start, began_empty): (Start, bool),
    ) -> Result<CardText, Refusal> {
        let desk = Desk {
            store: self.folder.shared().reading(),
            session,
            build: self.folder.build(),
            home: &self.home,
            in_wake: false,
            doorbell: &Doorbell::of(&self.home),
            stands: &self.daemon,
            start,
            began_empty,
        };
        let card = CardArgs { hook, co: None };
        card.text(&desk, CO, |_| {
            Ok(Pinned {
                pin: PIN.to_owned(),
                file: None,
            })
        })
    }

    /// A decision the owner took on `said`, recorded by the manager.
    fn decide(&self, said: &str, words: &str) -> Outcome {
        self.record(self.decision(said, words))
    }

    /// A decision of the task that the owner took on `said`, as the manager gives it.
    fn decision(&self, said: &str, words: &str) -> DecisionAdd {
        DecisionAdd {
            said: Some(said.parse().expect("a day")),
            source: Some(
                format!("chat:{}", said.replace('-', ""))
                    .parse()
                    .expect("a place"),
            ),
            settles: Some(format!("{said} settles it")),
            task: self.task.parse().ok(),
            reach: ReachFlags {
                whom: Some("company".parse().expect("a level")),
                rows: None,
                ends: Some("replaced".parse().expect("an end")),
            },
            replaces: Some(Replaces::Nothing),
            words: Some(words.to_owned()),
            words_file: None,
            word: None,
            keeps: None,
            feature: Some(Touches(Vec::new())),
            features: None,
            split_file: None,
            asked: Vec::new(),
        }
    }

    /// `add` run by the manager.
    fn record(&self, add: DecisionAdd) -> Outcome {
        let manager = session("local_manager");
        let store = self.folder.store();
        let pen = Pen {
            office: Office {
                store: store.reading(),
                session: &manager,
                home: &Home::of_env()?,
                build: self.folder.build(),
                decisions_md: self.folder.root().join("decisions.md"),
                now: NOW.parse::<At>()?,
            },
            store,
            config: &Config::load(self.folder.build())?,
        };
        match add.run(&pen, &Scripted::new(), || {
            Err(Refusal::new("no task is opened"))
        })? {
            Added::Recorded(_) => Ok(()),
            Added::Asked(asked) => Err(asked.to_string().into()),
        }
    }

    /// The hall whose daemon answers the session's open items with `items`.
    fn holding(mut self, items: Result<Vec<Item>, &str>) -> Hall {
        self.daemon.items = items.map_err(str::to_owned);
        self
    }

    /// A blocker `id` of the task, which waits on `to`.
    fn block(&self, id: &str, to: &str, what: &str) -> Outcome {
        let blocker = Blocker {
            id: id.into(),
            role: "developer".into(),
            what: what.into(),
            to: to.into(),
            options: Vec::new(),
            recommend: String::new(),
            details: None,
        };
        self.folder.append(
            &self.task,
            &session("local_developer"),
            blocker.into(),
            None,
        )?;
        Ok(())
    }

    /// `change` written to the staff log.
    fn staff(&self, change: Change, kind: &str) -> Outcome {
        let line = change.line()?;
        self.folder
            .store()
            .write(|write| write.add_lines(FOLDER, slice::from_ref(&line), kind))?;
        Ok(())
    }
}

/// A manager off the staff reads the recall rule, its queue, the blocks it answers, what waits on the owner, and
/// the owner's decisions in force on the open tasks, and is no standing member.
/// Break: list the blocks of every role; the architect's shows.
#[test]
fn a_manager_reads_what_is_open_and_the_decisions_in_force() -> Outcome {
    let at: At = "2026-12-18T02:00:00+00:00".parse()?;
    let from = member_name("dev-4");
    let ask = Item::Ask {
        id: "M-200007".parse()?,
        from: from.clone(),
        at,
        review: None,
        left: Vec::new(),
    };
    let unread = Item::Unread {
        id: "M-200009".parse()?,
        from,
        at,
        wake: Wake::Now,
        quiet: false,
        landed: None,
    };
    let hall = Hall::open().holding(Ok(vec![ask, unread]));
    hall.decide("2026-12-10", "keep the old list for two hours")?;
    hall.decide("2026-11-01", "an old word still in force")?;
    hall.block("B1", OWNER_WORD, "the production key")?;
    hall.block("B2", MANAGER, "which release\ntakes it")?;
    hall.block("B3", "architect", "the shape of the index")?;
    let card = CardText {
        text: include_str!("../staff/manager.txt").replace("OWNER", &OWNER),
        standing: false,
        role: Some(MANAGER.to_owned()),
    };
    assert_eq!(hall.card("manager", true)?, card);
    assert_eq!(hall.card("manager", false)?, card, "by hand");
    Ok(())
}

/// Breaks, each in turn: read the blockers alone; list a question for another role; or keep silent where the questions
/// are not known.
#[test]
fn a_manager_s_card_lists_the_questions_it_answers() -> Outcome {
    let mut hall = Hall::open();
    let asked = [
        ("Q-0001", MANAGER, "which lamp"),
        ("Q-0002", "architect", "which shape"),
    ];
    let raised = asked
        .into_iter()
        .map(|(id, to, what)| -> Result<_, Box<dyn Error>> {
            let raised = Raised {
                id: RaisedId::Question(id.parse()?),
                to: to.to_owned(),
                since: "2026-12-18T02:00:00+00:00".parse()?,
                blocks: true,
                stands: raised::Stands::Open {
                    asker: "local_developer".to_owned(),
                    what: what.to_owned(),
                    beside: Vec::new(),
                },
            };
            Ok((hall.task.parse()?, raised))
        });
    hall.daemon.questions = Ok(raised.collect::<Result<_, Box<dyn Error>>>()?);
    let text = hall.card("manager", true)?.text;
    assert!(
        text.contains("T-0001 Q-0001: which lamp (waits on you since 2026-12-18)"),
        "{text}"
    );
    assert!(!text.contains("which shape"), "{text}");
    hall.daemon.questions = Err("the daemon does not answer".to_owned());
    let text = hall.card("manager", true)?.text;
    let line = "whether a question holds a task is not known: the daemon does not answer";
    assert!(text.contains(line), "{text}");
    Ok(())
}

/// A decision a later one replaced, and one of a closed task, are in force no more: neither shows, by hook or by hand,
/// and neither counts as left out.
/// Break: list every recorded decision; "2026-12-08 settles it" shows.
/// Break: list the closed tasks' decisions; "2026-12-12 settles it" shows.
#[test]
fn a_manager_s_card_leaves_out_what_is_no_longer_in_force() -> Outcome {
    let hall = Hall::open();
    let manager = session("local_manager");
    let closed = hall.folder.create("Closed", &manager).id;
    hall.decide("2026-12-08", "keep it for a day")?;
    hall.record(DecisionAdd {
        replaces: Some("P-0001".parse()?),
        ..hall.decision("2026-12-09", "keep it for two days")
    })?;
    hall.record(DecisionAdd {
        task: Some(closed.parse()?),
        ..hall.decision("2026-12-12", "ship the old page")
    })?;
    hall.folder.append(
        &closed,
        &manager,
        step(Step::Done, "stopped: not needed"),
        None,
    )?;
    let text = hall.card("manager", true)?.text;
    assert!(
        text.ends_with(&format!(
            "{OWNER}'s decisions in force on the open tasks, newest first:\n  P-0002 2026-12-09 2026-12-09 settles it\n"
        )),
        "{text}"
    );
    assert_eq!(hall.card("manager", false)?.text, text, "by hand");
    Ok(())
}

/// A manager whose queue does not read still reads the rest, and the command that prints its messages.
#[test]
fn a_manager_s_card_says_when_its_queue_did_not_read() -> Outcome {
    let hall = Hall::open().holding(Err("cannot read your queue: no daemon"));
    let text = hall.card("manager", true)?.text;
    assert!(
        text.ends_with("Open items:\n  cannot read your queue: no daemon; run `/opt/co/bin/co msg inbox`\n"),
        "{text}"
    );
    Ok(())
}

/// The hook's card stays within the 10,000 characters Claude Code keeps, a stop's line included: whole lines, open
/// items in half the room and the newest decisions in the rest, then how many were left out; by hand it prints every
/// line.
/// Break: print each section whole; the card passes the limit.
/// Break: give open items all the room; decisions are left out.
#[test]
fn a_manager_s_hook_card_fits_one_hook_s_output_and_counts_the_rest() -> Outcome {
    const BLOCKS: usize = 28;
    const DECISIONS: usize = 12;
    let hall = Hall::open().saying(Ok(Some("a stop of yours stands")));
    for n in 0..BLOCKS {
        hall.block(
            &format!("B{n}"),
            MANAGER,
            &format!("{} end-{n}", "word ".repeat(50)),
        )?;
    }
    for n in 0..DECISIONS {
        hall.record(DecisionAdd {
            settles: Some("settled ".repeat(30)),
            ..hall.decision(&format!("2026-12-{:02}", n + 1), "said")
        })?;
    }
    let whole = hall.card("manager", false)?.text;
    let hooked = hall.card("manager", true)?.text;
    assert!(
        whole.chars().count() > HookRoom::KEPT,
        "{} characters",
        whole.chars().count()
    );
    let length = hooked.chars().count();
    assert!(
        length <= HookRoom::KEPT && length > HookRoom::KEPT * 7 / 10,
        "{length} characters"
    );

    let (shown, last) = hooked
        .trim_end()
        .rsplit_once('\n')
        .ok_or("the card has more than one line")?;
    for line in shown.lines() {
        assert!(whole.lines().any(|every| every == line), "{line}");
    }
    let blocks = shown
        .lines()
        .filter(|line| line.contains("(waits on you "))
        .count();
    let decisions = shown
        .lines()
        .filter(|line| line.starts_with("  P-"))
        .count();
    assert!(blocks > 0 && blocks < BLOCKS, "{blocks} blocks");
    assert_eq!(
        decisions, DECISIONS,
        "every decision fits the half open items leave"
    );
    assert_eq!(
        last,
        format!(
            "Left out: {} open items and {} decisions; `/opt/co/bin/co staff card` prints every one.",
            BLOCKS - blocks,
            DECISIONS - decisions
        )
    );
    assert!(!whole.contains("Left out"), "{whole}");
    Ok(())
}

/// A member's card asks for a wait until its mod listens on the socket under its home. Break: print it as if none did.
#[test]
fn a_member_s_card_leaves_the_wait_to_a_mod_that_listens() -> Outcome {
    // The path of a socket has room for about 100 characters, and the folder for temporary files takes most of them.
    let short = tempfile::Builder::new().prefix("co").tempdir_in("/tmp")?;
    let hall = Hall {
        home: Home::at(short.path()),
        ..Hall::open()
    };
    hall.hire("2026-12-17T10:00:00+00:00".parse()?)?;
    let wait = format!("`{CO} msg wait`");
    let card = hall.card("developer", true)?.text;
    assert!(card.contains(&wait), "{card}");
    let listener =
        Doorbell::of(&hall.home).listen(&company_session("local_developer"))?;
    let card = hall.card("developer", true)?.text;
    assert!(!card.contains(&wait), "{card}");
    drop(listener);
    Ok(())
}

/// The owner's hold is the first line a standing member reads, before its card. Break: take `standing` from the hook
/// flag, and the manager above reads as standing.
#[test]
fn a_member_reads_the_owners_hold_before_its_card() -> Outcome {
    let hall = Hall::open();
    let at: At = "2026-12-17T10:00:00+00:00".parse()?;
    hall.hire(at)?;
    let card = hall.card("developer", true)?;
    assert!(
        card.text.contains(&format!("`{CO} roles card`")),
        "{}",
        card.text
    );
    let asked = hall.daemon.asked.get();
    let held = Change::Held {
        at,
        entry: "u-1".into(),
        words: "stop all".into(),
        except: Default::default(),
    };
    hall.staff(held, "staff hold")?;
    let held = CardText {
        text: format!(
            "held by {OWNER} since 2026-12-17 10:00 UTC: wait\n{}",
            card.text
        ),
        standing: true,
        role: Some("developer".to_owned()),
    };
    assert_eq!(hall.card("developer", true)?, held);
    assert_eq!(
        hall.daemon.asked.get(),
        asked,
        "the hold is read from the store"
    );
    Ok(())
}

/// A hold that lets many rows go on takes one short line of a start: it names the whole tasks, counts the single rows and
/// says what names them, while a lone row stands by its name. Breaks: print the hold as `co next` does, and the line grows
/// with each row; count a lone row, and its member asks for the name.
#[test]
fn a_start_counts_the_single_rows_that_go_on() -> Outcome {
    let hall = Hall::open();
    let at: At = "2026-12-17T10:00:00+00:00".parse()?;
    hall.hire(at)?;
    let rows = (1..=40).map(|row| format!("T-0002/Row{row}"));
    let held = Change::Held {
        at,
        entry: "u-1".into(),
        words: "stop all but these".into(),
        except: rows.chain(["T-0001".to_owned()]).collect(),
    };
    hall.staff(held, "staff hold")?;
    let card = hall.card("developer", true)?;
    assert_eq!(
        card.text.lines().next().map(str::to_owned),
        Some(format!(
            "held by {OWNER} since 2026-12-17 10:00 UTC but for T-0001 and 40 single rows, which `co next` names: no \
             other row is offered, taken, freed or merged, but the review of a request from outside the company is"
        ))
    );
    let held = Change::Held {
        at: "2026-12-17T10:05:00+00:00".parse()?,
        entry: "u-2".into(),
        words: "stop all but this".into(),
        except: ["T-0002/Row1".to_owned()].into(),
    };
    hall.staff(held, "staff hold")?;
    let card = hall.card("developer", true)?;
    let first = card.text.lines().next().unwrap_or_default();
    assert!(
        first.contains(" but for T-0002/Row1: no other row "),
        "{first}"
    );
    Ok(())
}

/// After a compaction, and only then, a member reads where to go on. Break: say it at every start.
#[test]
fn a_member_reads_where_to_go_on_after_a_compaction_alone() -> Outcome {
    let hall = Hall::open();
    hall.hire("2026-12-17T10:00:00+00:00".parse()?)?;
    let bare = hall.card("developer", true)?.text;
    let compacted = hall
        .started(&session("local_developer"), true, Start::Compacted)?
        .text;
    let more = compacted
        .strip_prefix(&bare)
        .ok_or("the card comes first")?;
    assert!(
        more.starts_with("This conversation was compacted: "),
        "{more}"
    );
    assert_eq!(more.lines().count(), 1);
    Ok(())
}

/// What a start prints for a member with no message, decision or stop fits in 1,700 characters. Break: print how a message
/// is answered, which stands beside each message.
#[test]
fn a_members_start_stays_short() -> Outcome {
    let hall = Hall::open();
    hall.hire("2026-12-17T10:00:00+00:00".parse()?)?;
    let start = hall.card("developer", true)?.text;
    let length = start.chars().count();
    assert!(length <= 1_700, "{length} characters:\n{start}");
    Ok(())
}

/// A person's stop of a member is the first line it reads, as the daemon's `msg.stands` judges it over the
/// transcripts it has read, so a session's start reads no transcript itself. Break: the card judges the stop over the
/// home's transcripts, which hold none.
#[test]
fn a_member_reads_the_daemons_stop_line_before_its_card() -> Outcome {
    let stop =
        format!("a stop of yours at 2026-12-17 10:05 stands (alone): wait for {OWNER}");
    let hall = Hall::open().saying(Ok(Some(&stop)));
    hall.hire("2026-12-17T10:00:00+00:00".parse()?)?;
    let card = hall.card("developer", true)?;
    assert_eq!(card.text.lines().next(), Some(stop.as_str()));
    assert_eq!(hall.daemon.asked.get(), 1);
    Ok(())
}

/// A member whose daemon does not answer reads first that its stop cannot be told, and its card after it. Break: the
/// card leaves the line out when the daemon does not answer.
#[test]
fn a_member_whose_daemon_does_not_answer_reads_that_a_stop_cannot_be_told() -> Outcome {
    let hall = Hall::open().saying(Err("co daemon not answering"));
    hall.hire("2026-12-17T10:00:00+00:00".parse()?)?;
    let card = hall.card("developer", true)?;
    assert_eq!(
        card.text.lines().next().map(str::to_owned),
        Some(format!(
            "the daemon did not say whether a stop of yours stands: co daemon not answering; wait for {OWNER}"
        ))
    );
    assert!(card.standing);
    Ok(())
}

/// A team lead that keeps a list of its open work reads where it stands after its card, and one that keeps none, or
/// an empty one, reads the card alone. Break: name the list without a look at the file.
#[test]
fn a_team_lead_reads_where_its_own_open_work_stands() -> Outcome {
    let hall = Hall::open();
    hall.hire_as("lead-1", TEAM_LEAD, "2026-12-17T10:00:00+00:00".parse()?)?;
    let bare = hall.card(TEAM_LEAD, true)?.text;
    let list = hall.home.work().join("lead-1").join("open.md");
    fs::create_dir_all(list.parent().ok_or("a folder")?)?;
    fs::write(&list, "")?;
    assert_eq!(hall.card(TEAM_LEAD, true)?.text, bare, "an empty list");
    fs::write(&list, "- a watch to start again\n")?;
    let card = hall.card(TEAM_LEAD, true)?.text;
    let line = card.strip_prefix(&bare).ok_or("the card comes first")?;
    assert!(line.contains(&format!("`{}`", list.display())), "{line}");
    assert!(!line.contains("cut it"), "{line}");

    fs::write(&list, "a line\n".repeat(3_000))?;
    let card = hall.card(TEAM_LEAD, true)?.text;
    assert!(card.contains("It holds 21 KB"), "{card}");
    assert!(card.contains("cut it to 16 KB"), "{card}");
    Ok(())
}

/// Of its list of open work and its note, a team lead reads the newer one alone. Breaks: name the list beside a newer note;
/// name a note older than the list; or name a note where no list is kept.
#[test]
fn a_team_lead_reads_the_newer_of_its_list_and_its_note() -> Outcome {
    let hall = Hall::open();
    hall.hire_as("lead-1", TEAM_LEAD, "2026-12-17T10:00:00+00:00".parse()?)?;
    let work = hall.home.work().join("lead-1");
    fs::create_dir_all(&work)?;
    let (list, note) = (work.join("open.md"), work.join("next.md"));
    let bare = hall.card(TEAM_LEAD, true)?.text;
    fs::write(&note, "a row goes on\n")?;
    assert_eq!(hall.card(TEAM_LEAD, true)?.text, bare, "no list");
    fs::write(&list, "- a watch to start again\n")?;
    let written = |file: &Path, seconds| {
        let at = SystemTime::UNIX_EPOCH + Duration::from_secs(seconds);
        File::options().write(true).open(file)?.set_modified(at)
    };
    for (listed, noted, named, other) in [(20, 10, &list, &note), (10, 20, &note, &list)]
    {
        written(&list, listed)?;
        written(&note, noted)?;
        let card = hall.card(TEAM_LEAD, true)?.text;
        assert!(
            card.contains(&format!("read `{}` next", named.display())),
            "{card}"
        );
        assert!(!card.contains(&other.display().to_string()), "{card}");
    }
    Ok(())
}

/// A team lead whose conversation began empty reads its note from the last one, in place of an older list of open work; and one whose
/// new conversation the staff log does not hold hears it, or nobody would know why no row reaches it.
/// A team lead that goes on from an empty conversation reads what goes on, within one hook's output: a short part gives
/// its room to the long ones, each of which counts what it leaves out, and the decisions keep theirs.
/// Breaks, each in turn: send it to its old note; print the page at every start, or for each role; print a part whole; give each part the same
/// room; leave out why the page did not read.
#[test]
fn a_lead_s_empty_conversation_begins_with_what_goes_on() -> Outcome {
    let mut hall = Hall::open();
    let hired: At = "2026-12-17T10:00:00+00:00".parse()?;
    hall.hire(hired)?;
    hall.hire_as("lead-1", "team-lead", hired)?;
    let long = |what: &str| -> Vec<String> {
        let words = "word ".repeat(20);
        (0..200).map(|n| format!("{what} {n} {words}")).collect()
    };
    let one = vec!["dev-1 holds it".to_owned()];
    hall.daemon.overview = Ok(Overview {
        parts: vec![
            Part::of("Rows", Some("order --all"), Ok(long("row"))),
            Part::of("Held", None, Ok(one)),
            Part::of("Promises", None, Ok(Vec::new())),
            Part::of("Requests", None, Ok(long("request"))),
            Part::of("Asks", Some("next"), Err(Refusal::new("no daemon"))),
        ],
    });
    hall.daemon.decided = Ok(Some("the owner's decisions".to_owned()));
    let begins = |role: &str, empty| {
        hall.begun(
            &session(&format!("local_{role}")),
            true,
            (Start::Same, empty),
        )
    };
    let work = hall.home.work().join("lead-1");
    fs::create_dir_all(&work)?;
    fs::write(work.join("next.md"), "an old note\n")?;
    let page = begins("team-lead", true)?.text;
    assert!(!page.contains("next.md"), "{page}");
    let length = page.encode_utf16().count();
    assert!(length <= HookRoom::KEPT, "{length} characters");
    let shown = |what: &str| {
        let lines = page.lines();
        lines
            .filter(|line| line.starts_with(&format!("  {what} ")))
            .count()
    };
    let (rows, requests) = (shown("row"), shown("request"));
    assert!(
        rows > 5 && rows.abs_diff(requests) <= 1,
        "{rows}, {requests}"
    );
    for once in [
        "Held:\n  dev-1 holds it\n",
        "Promises: none\n",
        "Asks:\n  not read: no daemon\n",
        &format!("  {} more: `{CO} order --all`\n", 200 - rows),
        &format!("  {} more\n", 200 - requests),
        "the owner's decisions\n",
    ] {
        assert_eq!(page.matches(once).count(), 1, "{once}: {page}");
    }
    for (role, empty) in [("team-lead", false), ("developer", true)] {
        let card = begins(role, empty)?.text;
        assert!(!card.contains("Held:"), "{role}, {empty}: {card}");
    }

    hall.daemon.overview = Err("the daemon is down".to_owned());
    let lead = session("local_team-lead");
    let card = hall.begun(&lead, true, (Start::Same, true))?.text;
    let why = format!("not read: the daemon is down. `{CO} staff overview` prints it.");
    assert!(card.contains(&why), "{card}");
    Ok(())
}

/// Breaks: call the note the last conversation's at every start, or one written before that; leave the failed write out.
#[test]
fn a_team_lead_s_card_names_the_note_of_the_last_conversation_and_a_start_that_was_not_written()
-> Outcome {
    let hall = Hall::open();
    hall.hire_as("lead-1", TEAM_LEAD, "2026-12-17T10:00:00+00:00".parse()?)?;
    let member = session("local_team-lead");
    let work = hall.home.work().join("lead-1");
    fs::create_dir_all(&work)?;
    fs::write(work.join("open.md"), "- a watch to start again\n")?;
    let bare = hall.card(TEAM_LEAD, true)?.text;
    let since: At = "2026-12-17T11:00:00+00:00".parse()?;
    let empty = |since| hall.started(&member, true, Start::Empty(since));
    assert_eq!(empty(since)?.text, bare, "no note");

    let note = work.join("next.md");
    fs::write(&note, "the row ended; nothing is left\n")?;
    let named = format!("read `{}` first", note.display());
    let card = empty(since)?.text;
    assert!(card.contains(&named), "{card}");
    assert_eq!(card.matches("next.md").count(), 1, "{card}");
    assert!(!card.contains("open.md"), "the note is newer: {card}");
    let newer = format!("read `{}` next", note.display());
    for start in [
        Start::Same,
        Start::Other,
        Start::Empty("2999-01-01T00:00:00+00:00".parse()?),
    ] {
        let card = hall.started(&member, true, start.clone())?.text;
        assert!(card.contains(&newer), "{start:?}: {card}");
        assert!(!card.contains(&named), "{start:?}: {card}");
    }

    let failed = hall.started(
        &member,
        true,
        Start::Unwritten("the disk is full".to_owned()),
    )?;
    assert!(
        failed.text.contains("began: the disk is full."),
        "{}",
        failed.text
    );
    Ok(())
}

/// A member of another role hears in an empty conversation where its work stands, and of no file of its own.
/// Breaks: name its note or its list; or say so at a start that is not empty.
#[test]
fn a_member_s_empty_conversation_is_told_of_no_file() -> Outcome {
    let hall = Hall::open();
    hall.hire("2026-12-17T10:00:00+00:00".parse()?)?;
    let bare = hall.card("developer", true)?.text;
    let work = hall.home.work().join("dev-1");
    fs::create_dir_all(&work)?;
    for file in ["open.md", "next.md"] {
        fs::write(work.join(file), "of before\n")?;
    }
    assert_eq!(hall.card("developer", true)?.text, bare);
    let since: At = "2026-12-17T11:00:00+00:00".parse()?;
    let member = session("local_developer");
    let card = hall.started(&member, true, Start::Empty(since))?.text;
    let told = card.strip_prefix(&bare).ok_or("the card comes first")?;
    assert!(told.contains(&format!("`{CO} next`")), "{told}");
    assert!(
        told.contains(&format!("`{CO} summary <task> <row>`")),
        "{told}"
    );
    assert!(!told.contains(".md"), "{told}");
    Ok(())
}

/// Breaks, each in turn: take a resumed conversation for an empty one, or a compaction for a new one; write it for a
/// member the settings do not name, for one whose conversation is not known, or for the conversation that runs.
#[test]
fn a_session_s_start_tells_which_conversation_began() -> Outcome {
    let hall = Hall::open();
    hall.hire("2026-12-17T10:00:00+00:00".parse()?)?;
    let at: At = NOW.parse()?;
    let began = |conversation: &str, empty| Began {
        at,
        session: "local_developer".to_owned(),
        conversation: conversation.to_owned(),
        empty,
    };
    let start = |json: &str, served: &ForWhom| -> Result<Option<Began>, Box<dyn Error>> {
        let roster = Roster::of(&**hall.folder.shared().reading())?;
        let fresh = FreshStart {
            served,
            roster: &roster,
            reviews: None,
        };
        let input: StartInput = serde_json::from_str(json)?;
        Ok(input.began(&fresh, "local_developer", at))
    };
    let all = ForWhom::Every(Every::All);
    let clear = r#"{"session_id": "c-2", "source": "clear"}"#;
    assert_eq!(start(clear, &all)?, None, "no conversation of it is known");

    hall.staff(Change::Began(began("c-1", false)), "began")?;
    for (source, empty) in [
        ("startup", Some(true)),
        ("clear", Some(true)),
        ("resume", Some(false)),
        ("fork", Some(false)),
        ("compact", None),
        ("another", None),
    ] {
        let json = format!(r#"{{"session_id": "c-2", "source": "{source}"}}"#);
        assert_eq!(
            start(&json, &all)?,
            empty.map(|empty| began("c-2", empty)),
            "{source}"
        );
    }
    assert_eq!(start(r#"{"session_id": "c-2"}"#, &all)?, None, "no source");
    assert_eq!(
        start(r#"{"session_id": "c-1", "source": "clear"}"#, &all)?,
        None,
        "the same one"
    );
    let named = |entry: &str| ForWhom::Members(vec![entry.to_owned()]);
    assert_eq!(start(clear, &named("dev-3"))?, None, "not named");
    assert_eq!(
        start(clear, &named("developer"))?,
        Some(began("c-2", true)),
        "its role is"
    );
    Ok(())
}

/// A member's card reads the roster and no task, so a task log that does not read leaves the member its card. Break:
/// look the member up in the directory first.
#[test]
fn a_member_reads_its_card_while_a_task_log_does_not_read() -> Outcome {
    let hall = Hall::open();
    hall.hire("2026-12-17T10:00:00+00:00".parse()?)?;
    let card = hall.card("developer", true)?;
    let log = hall.folder.root().join(&hall.task).join(CURRENT);
    fs::set_permissions(&log, fs::Permissions::from_mode(0o000))?;
    assert_eq!(hall.card("developer", true)?, card);
    assert!(card.standing);
    assert!(
        hall.card("peer", true).is_err(),
        "a session off the staff is looked up in the tasks"
    );
    Ok(())
}

/// A manager on the staff reads a card and is told apart from the standing members.
/// Break: take a manager on the staff for a standing member.
#[test]
fn a_manager_on_the_staff_manages_and_is_no_standing_member() -> Outcome {
    let hall = Hall::open();
    hall.hire_as("boss", MANAGER, "2026-12-17T10:00:00+00:00".parse()?)?;
    let card = hall.card(MANAGER, true)?;
    assert!(
        card.role.as_deref() == Some(MANAGER) && !card.standing,
        "{card:?}"
    );
    Ok(())
}

/// A Claude session that joined as a member, whose own id the roster does not name, reads the member's card. Break:
/// look the session up by its id alone.
#[test]
fn a_session_that_joined_as_a_member_reads_the_members_card() -> Outcome {
    let hall = Hall::open();
    hall.hire("2026-12-17T10:00:00+00:00".parse()?)?;
    let joined = Joined {
        claude_session: "claude-1".into(),
    };
    hall.folder
        .append(&hall.task, &session("local_developer"), joined.into(), None)?;
    let claude = Session {
        claude: Some("claude-1".into()),
        ..session("claude-1")
    };
    assert_eq!(hall.card_of(&claude, true)?, hall.card("developer", true)?);
    Ok(())
}

/// A session off the staff that manages nothing reads nothing at start, and is refused without `--hook`.
#[test]
fn a_session_off_the_staff_reads_nothing_and_is_refused_without_the_hook() -> Outcome {
    let hall = Hall::open();
    let card = CardText {
        text: String::new(),
        standing: false,
        role: None,
    };
    assert_eq!(hall.card("developer", true)?, card);
    let refused = hall
        .card("developer", false)
        .err()
        .map(|r| r.reason().to_owned());
    assert_eq!(
        refused.as_deref(),
        Some(
            "this session is not on the staff: its manager puts it there with `co staff hire`"
        )
    );
    Ok(())
}

/// Break: leave the decisions out of a member's card, and a session after a compaction works past them.
#[test]
fn a_member_s_card_ends_with_the_decisions_for_its_rows() -> Outcome {
    let mut hall = Hall::open();
    hall.hire(NOW.parse()?)?;
    let before = hall.card("developer", true)?.text;
    let decided = "1 decision holds:\n- the page is blue";
    hall.daemon.decided = Ok(Some(decided.to_owned()));
    assert_eq!(
        hall.card("developer", true)?.text,
        format!("{before}\n\n{decided}\n")
    );
    hall.daemon.decided = Err("no daemon".to_owned());
    let text = hall.card("developer", true)?.text;
    assert!(
        text.contains("were not read: no daemon. `co decision list <task> --row <row>`"),
        "{text}"
    );
    Ok(())
}
