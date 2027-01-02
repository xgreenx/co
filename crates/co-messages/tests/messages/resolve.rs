//! `queue.resolve`, `queue.gate`, `pr.hold` and `pr.unhold` through their served routes: while a manager's gate stands,
//! each ask logged after it waits in its member's queue until the member answers it, hands it on or parks it; a park
//! returns the ask at its moment, its awaited answer or its pull request's settle; no member resolves another's ask; a
//! pull request stays held until its holder or a manager lets it go.

use std::{
    collections::BTreeMap,
    fs,
    path::PathBuf,
    sync::{
        Arc,
        Mutex,
        atomic::{
            AtomicUsize,
            Ordering,
        },
    },
};

use crate::{
    traffic::Screened,
    word_mail::Everybody,
};
use co_core::{
    At,
    Clock,
    LONGEST_TEXT,
    Limit,
    Never,
    PullRequestRef,
    Refusal,
    RunRef,
    StaffLimits,
    TaskId,
    WATCHER,
    daemon::{
        Caller,
        Handler,
        Reply,
        Route,
    },
    details::{
        Belongs,
        Details,
        Draft,
    },
};
use co_fixtures::{
    clock::Hands,
    github::nothing_before,
    member_name,
    settings::settings,
};
use co_github::{
    MergeMethod,
    RunStand,
    Seen,
    WaitsOn,
};
use co_messages::{
    answer::{
        Answer,
        Asking,
        Identify,
        Served,
    },
    awaited::{
        Add,
        AddRoute,
        DoneRoute,
        Edit,
        EditRoute,
        Link,
        ListRoute,
    },
    button::Act,
    doubles::{
        NoSecret,
        Unasked,
    },
    envelope::{
        AnsweredBy,
        Kind,
        MergeAsk,
        MessageId,
        Outgoing,
        ReadRoute,
        SendRoute,
        SentTo,
    },
    files::Files,
    members::{
        Reach,
        Staff,
    },
    messages::{
        mailroom::{
            History,
            Mailroom,
        },
        record::{
            Awaited,
            Ending,
            Merge,
            PressSeen,
            Pressed,
            Record,
            Sent,
            Settling,
            Until,
            Wake,
        },
        room::Room,
    },
    msg::{
        acted::{
            Acts,
            AskedAct,
            OwedAct,
        },
        answer_files::AnswerFiles,
        delivered::Deliveries,
        reads::Reading,
        resolve::Resolving,
    },
    queue::{
        Finding,
        Gate,
        GateRoute,
        Gating,
        HeldPr,
        HoldPr,
        HoldRoute,
        HoldsRoute,
        Item,
        Listed,
        OpenRoute,
        Owing,
        Resolve,
        ResolveRoute,
        Resolved,
        ReviewAsk,
        SelfMerge,
        SelfMergeRoute,
        SelfMergeSwitch,
        SelfMergeSwitchRoute,
        UnholdPr,
        UnholdRoute,
    },
    send::{
        Secrets,
        Sending,
        Settlements,
    },
    word::Words,
};
use co_store::{
    Need,
    Needed,
    Stands,
    called::called,
    roster::{
        Directory,
        Former,
    },
    store::CURRENT,
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::{
    Serialize,
    de::DeserializeOwned,
};
use serde_json::value::to_raw_value;
use tempfile::TempDir;

pub(crate) const ME: &str = "local_me";
pub(crate) const LEAD: &str = "local_lead";
pub(crate) const OTHER: &str = "local_other";
pub(crate) const BOSS: &str = "local_boss";
/// The session that was `other` before `local_other`, off the staff.
const BEFORE: &str = "local_before";
/// The session that was `gone` on the staff, a name no member has now.
const GONE: &str = "local_gone";
/// A task's member, never on the staff, whose session name is `other` too.
const NAMESAKE: &str = "local_namesake";
const CALLER: Caller = Caller {
    pid: 4242,
    pid_version: 7,
};
const PR: &str = "https://github.com/ada/company/pull/12";

/// Two developers, their lead and the manager, each standing; two sessions that left the staff; and a task's member with
/// a standing one's name. The developers lead a task too, so everybody is written to by name.
pub(crate) fn directory() -> Directory {
    let names = [
        (ME, "me"),
        (LEAD, "lead-1"),
        (OTHER, "other"),
        (BOSS, "boss"),
        (NAMESAKE, "other"),
    ];
    Directory {
        names: names
            .iter()
            .map(|(id, name)| (id.to_string(), name.to_string()))
            .collect(),
        roles: [
            (
                "developer".to_owned(),
                [ME, OTHER].map(str::to_owned).into(),
            ),
            ("manager".to_owned(), [BOSS].map(str::to_owned).into()),
            (
                "team-lead".to_owned(),
                [LEAD, ME, OTHER].map(str::to_owned).into(),
            ),
        ]
        .into(),
        aliases: Default::default(),
        former: [(BEFORE, "other", Some(OTHER)), (GONE, "gone", None)]
            .map(|(id, name, heir)| {
                let former = Former {
                    name: name.to_owned(),
                    heir: heir.map(str::to_owned),
                };
                (id.to_owned(), former)
            })
            .into(),
        staff: [
            (ME, "developer"),
            (LEAD, "team-lead"),
            (OTHER, "developer"),
            (BOSS, "manager"),
        ]
        .map(|(member, role)| (member.to_owned(), role.to_owned()))
        .into(),
        ..Directory::default()
    }
}

pub(crate) struct Fixed(pub(crate) Reach);

impl Staff for Fixed {
    fn reach(&self) -> Result<Reach, Refusal> {
        Ok(self.0.clone())
    }
}

/// No member owes an answer on what it learned.
pub(crate) struct OwesNone;

impl Owing for OwesNone {
    fn learned(&self, _: &str) -> Result<Vec<TaskId>, Refusal> {
        Ok(Vec::new())
    }

    fn acts(&self, _: &[OwedAct]) -> Result<Acts, Refusal> {
        Ok(Acts::default())
    }
}

/// Every caller runs as one member's session.
struct As(&'static str);

impl Identify for As {
    fn asking(&self, _: &Caller) -> Result<Asking, Refusal> {
        Ok(Asking {
            name: member_name(directory().label(self.0)),
            member: self.0.parse().expect("a session"),
            session: self.0.parse().expect("a session"),
        })
    }
}

/// Each text that says `hunter2` holds a credential.
struct Password;

impl Secrets for Password {
    fn secret(&self, text: &str) -> Option<String> {
        text.contains("hunter2").then(|| "a password".to_owned())
    }
}

/// GitHub as a park reads it: PR 13 merged, PR 14 unread, PR 15 open at its first read and merged at every later one,
/// PR 16 closed unmerged, PR 17 merged with no commit named yet, every other open.
#[derive(Default)]
struct Prs {
    reads_of_15: AtomicUsize,
    /// How each run stands, by its id; one not here does not read.
    runs: Arc<Mutex<BTreeMap<u64, RunStand>>>,
}

impl Settlements for Prs {
    fn settled(&self, pr: &PullRequestRef) -> Result<Option<Ending>, Refusal> {
        match pr.number {
            13 | 17 => Ok(Some(Ending::Merged("ada".to_owned()))),
            14 => Err(Refusal::new("gh: HTTP 502")),
            15 => Ok((self.reads_of_15.fetch_add(1, Ordering::SeqCst) > 0)
                .then(|| Ending::Merged("ada".to_owned()))),
            16 => Ok(Some(Ending::Closed)),
            _ => Ok(None),
        }
    }

    fn settling(&self, pr: &PullRequestRef) -> Result<Option<Settling>, Refusal> {
        let merge = Merge {
            head: "1".repeat(40),
            commit: "c".repeat(40),
        };
        Ok(self.settled(pr)?.map(|ending| match ending {
            Ending::Closed => Settling::Closed,
            _ => Settling::Merged((pr.number != 17).then_some(merge)),
        }))
    }

    fn run(&self, run: &RunRef) -> Result<RunStand, Refusal> {
        let runs = self.runs.lock().expect("the runs");
        runs.get(&run.id)
            .cloned()
            .ok_or_else(|| Refusal::new("gh: HTTP 404"))
    }
}

pub(crate) fn start() -> Timestamp {
    "2026-12-18T12:00:00Z".parse().expect("a moment")
}

/// A mailroom past its genesis line, and the routes that send, read and resolve in it.
pub(crate) struct Desk {
    folder: TempDir,
    pub(crate) room: Arc<Room>,
    clock: Arc<Hands>,
    pub(crate) sending: Sending,
    pub(crate) reading: Reading,
    /// GitHub's runs, as the settlements read them.
    runs: Arc<Mutex<BTreeMap<u64, RunStand>>>,
}

/// Details that leave nothing out.
fn whole() -> Draft {
    let choices = ["yes: it goes live", "no: it waits"]
        .map(|choice| choice.parse().expect("a choice"));
    Draft {
        task: Some(Belongs::Task("T-0001".parse().expect("a task"))),
        step: Some("Drawn.".to_owned()),
        why: Some("The printer waits.".to_owned()),
        act: Some(vec!["Open it.".to_owned(), "Press it.".to_owned()]),
        because: Some("It is cheaper.".to_owned()),
        choices: Some(choices.into()),
        takes: Some("one press".to_owned()),
        by: Some("no hurry".to_owned()),
        undo: Some("Until it prints.".to_owned()),
        holds: None,
    }
}

/// The owner's list, asked of a desk.
trait OwnersList {
    /// `who`'s item to do `what`, which waits on `link`, its number.
    fn add(
        &self,
        who: &'static str,
        what: &str,
        link: Option<&str>,
    ) -> Result<u32, String>;

    /// The numbers on the list, as `who` reads it.
    fn listed(&self, who: &'static str) -> Vec<u32>;
}

impl OwnersList for Desk {
    fn add(
        &self,
        who: &'static str,
        what: &str,
        link: Option<&str>,
    ) -> Result<u32, String> {
        let add = Add {
            what: what.to_owned(),
            recommend: "yes".parse().expect("an answer"),
            details: whole(),
            row: None,
            button: None,
            link: link.map(|link| {
                link.parse().map_or_else(
                    |_| Link::Run(link.parse().expect("a run")),
                    Link::PullRequest,
                )
            }),
            unlike: self.listed(BOSS),
        };
        Desk::ask::<AddRoute, _>(self.sending.clone(), who, &add).map(|item| item.n)
    }

    fn listed(&self, who: &'static str) -> Vec<u32> {
        let items =
            Desk::ask::<ListRoute, _>(self.sending.clone(), who, &()).expect("the list");
        items.iter().map(|item| item.n).collect()
    }
}

/// Break: take a number from how many items stand on the list, and the third item gets the second's number.
#[test]
fn a_manager_s_item_stands_on_the_list_every_member_reads_until_a_manager_takes_it_off() {
    let desk = Desk::new();
    assert_eq!(desk.add(BOSS, "Pick a name.", None), Ok(1));
    assert_eq!(desk.add(BOSS, "Merge the menu.", Some(PR)), Ok(2));
    assert_eq!(desk.listed(ME), [1, 2]);

    let done = Desk::ask::<DoneRoute, _>(desk.sending.clone(), BOSS, &2);
    assert_eq!(done.map(|item| item.what), Ok("Merge the menu.".to_owned()));
    let again = Desk::ask::<DoneRoute, _>(desk.sending.clone(), BOSS, &2);
    assert_eq!(
        again.map(|item| item.n),
        Err("no item 2 is on the owner's list; `co wait list` prints it".to_owned())
    );
    assert_eq!(desk.add(BOSS, "Pay the printer.", None), Ok(3));
    assert_eq!(desk.listed(BOSS), [1, 3]);
}

/// Break: take it off all the same, and what the owner pressed goes on with no card that says so.
#[test]
fn an_item_stays_on_the_list_while_a_press_of_it_is_open() {
    let desk = Desk::new();
    assert_eq!(desk.add(BOSS, "Merge the menu.", Some(PR)), Ok(1));
    let at: At = start().into();
    let seen = |seen| Record::PressSeen(PressSeen { n: 1, at, seen });
    let pressed = Record::Pressed(Pressed {
        n: 1,
        at,
        browser: "the laptop".to_owned(),
        button: Some(merge(13, 'a')),
        step: 0,
        head: None,
        before: nothing_before(at),
    });
    let waits = Seen::Waits {
        on: WaitsOn::Conflict,
        why: "it conflicts with main".to_owned(),
    };
    desk.room.add(vec![pressed, seen(waits)]).expect("a log");
    let done =
        || Desk::ask::<DoneRoute, _>(desk.sending.clone(), BOSS, &1).map(|item| item.n);
    let refused = done().expect_err("the press is open");
    assert!(refused.contains("more is to come of it"), "{refused}");
    assert_eq!(desk.listed(BOSS), [1]);

    let why = "it is closed".to_owned();
    desk.room
        .add(vec![seen(Seen::NotDone { why })])
        .expect("a log");
    assert_eq!(done(), Ok(1));
}

/// Break: drop the manager check from either route, and any member lights the owner's mark or puts it out.
#[test]
fn only_a_manager_adds_an_item_or_takes_one_off() {
    let desk = Desk::new();
    assert_eq!(desk.add(BOSS, "Pick a name.", None), Ok(1));
    let refused = &*format!("the owner's list is a {}'s to change", called("manager"));
    for who in [ME, LEAD] {
        assert_eq!(desk.add(who, "Pay me.", None), Err(refused.to_owned()));
        let done = Desk::ask::<DoneRoute, _>(desk.sending.clone(), who, &1);
        assert_eq!(done.map(|item| item.n), Err(refused.to_owned()));
    }
    assert_eq!(desk.listed(BOSS), [1]);
}

/// Break: take a new item without its details, as a `co` older than them sends it, and the owner has to ask back.
#[test]
fn a_new_item_without_what_the_owner_needs_is_refused_naming_all_of_it() {
    let desk = Desk::new();
    let add = |details| {
        let add = Add {
            what: "Merge the menu.".to_owned(),
            recommend: "yes".parse().expect("an answer"),
            link: None,
            details,
            row: None,
            button: None,
            unlike: Vec::new(),
        };
        Desk::ask::<AddRoute, _>(desk.sending.clone(), BOSS, &add).map(|item| item.n)
    };
    let refused = add(Draft::default()).expect_err("no details");
    let all = "--task, --step, --why, --act, --because, --choice, --takes, --by, --undo";
    assert!(refused.contains(all), "{refused}");
    for (details, said) in [
        (
            Draft {
                why: Some("One.\nTwo.".to_owned()),
                ..whole()
            },
            "one line",
        ),
        (
            Draft {
                holds: Some(vec!["nobody".parse().expect("a name")]),
                ..whole()
            },
            "nobody",
        ),
        (
            Draft {
                holds: Some(vec!["7".parse().expect("a number")]),
                ..whole()
            },
            "no item 7",
        ),
    ] {
        let refused = add(details).expect_err("a refusal");
        assert!(refused.contains(said), "{refused}");
    }
    assert_eq!(desk.listed(BOSS), Vec::<u32>::new());
}

/// A daemon that knows only `yes` and `no` doesn't start on an `awaited` line with another answer, and passes over a
/// kind it doesn't know. Break: log every item as `awaited`.
#[test]
fn an_item_that_recommends_another_answer_is_logged_as_a_kind_of_its_own() {
    let desk = Desk::new();
    for (choices, recommend, kind) in [
        (["yes: it goes live", "no: it waits"], "no", "awaited"),
        (
            ["the first: red", "the second: blue"],
            "the second",
            "awaited_choice",
        ),
    ] {
        let add = Add {
            what: "Pick a menu.".to_owned(),
            recommend: recommend.parse().expect("an answer"),
            link: None,
            details: Draft {
                choices: Some(
                    choices
                        .map(|choice| choice.parse().expect("a choice"))
                        .into(),
                ),
                ..whole()
            },
            row: None,
            button: None,
            unlike: desk.listed(BOSS),
        };
        Desk::ask::<AddRoute, _>(desk.sending.clone(), BOSS, &add).expect("an item");
        let log = fs::read_to_string(desk.folder.path().join("messages").join(CURRENT))
            .expect("the log");
        let last = log.lines().last().expect("a line");
        assert!(last.contains(&format!("\"kind\": \"{kind}\"")), "{last}");
    }
    assert_eq!(desk.listed(BOSS), [1, 2]);
}

/// Break: log the edit as a new item, and its number, its adder or its moment changes; or fold no edit, and the next
/// start loses it.
#[test]
fn a_manager_writes_an_item_anew_and_it_keeps_its_number_and_its_moment() {
    let desk = Desk::new();
    let old = Record::Awaited(Awaited {
        n: 1,
        by: BOSS.to_owned(),
        at: desk.at(),
        what: "Merge the menu.".to_owned(),
        recommend: "yes".parse().expect("an answer"),
        link: None,
        run: None,
        details: None,
        button: None,
    });
    let logged = desk
        .room
        .append(|_| Ok::<_, Refusal>((vec![old], ())), |_, ()| ());
    logged.expect("an old item");
    let added = desk.at();
    desk.wind(SignedDuration::from_mins(5));

    let edit = |who, n, details| {
        let edit = Edit {
            n,
            what: None,
            recommend: None,
            details,
            row: None,
            button: None,
            no_button: false,
        };
        Desk::ask::<EditRoute, _>(desk.sending.clone(), who, &edit)
    };
    let part = || Draft {
        why: Some("The printer waits.".to_owned()),
        ..Draft::default()
    };
    let refused = edit(BOSS, 1, part()).expect_err("an old item holds no other detail");
    assert!(refused.contains("--task, --step, --act"), "{refused}");
    assert!(
        edit(ME, 1, whole())
            .expect_err("no manager")
            .contains("a manager's")
    );
    assert!(
        edit(BOSS, 2, whole())
            .expect_err("no item")
            .contains("no item 2")
    );
    let itself = Draft {
        holds: Some(vec!["1".parse().expect("a number")]),
        ..whole()
    };
    assert!(
        edit(BOSS, 1, itself)
            .expect_err("itself")
            .contains("wait on itself")
    );

    let held = Draft {
        holds: Some(vec!["other".parse().expect("a member")]),
        ..whole()
    };
    edit(BOSS, 1, held).expect("whole details");
    let later = Draft {
        why: Some("The printer left.".to_owned()),
        ..Draft::default()
    };
    let item = edit(BOSS, 1, later).expect("one detail of whole ones");
    assert_eq!(
        (item.n, item.what.as_str(), item.since),
        (1, "Merge the menu.", added)
    );
    let Some(Details {
        why, step, holds, ..
    }) = &item.details
    else {
        panic!("no details: {item:?}");
    };
    assert_eq!(
        (why.as_str(), step.as_str(), holds.len()),
        ("The printer left.", "Drawn.", 1)
    );
    let listed =
        Desk::ask::<ListRoute, _>(desk.sending.clone(), ME, &()).expect("the list");
    assert_eq!(listed, [item]);
}

/// The merge of PR `number` where it ends at `head`.
fn merge(number: u64, head: char) -> Act {
    Act::Merge {
        pr: format!("https://github.com/ada/company/pull/{number}")
            .parse()
            .expect("a PR"),
        head: head.to_string().repeat(40).parse().expect("a sha"),
        base: "main".to_owned(),
        how: MergeMethod::Squash,
        approves: true,
    }
}

/// Break: log the button beside the item and never fold it, and the next start loses it; or have an edit that names none
/// take it off.
#[test]
fn an_item_keeps_its_button_over_an_edit_and_a_restart_until_a_manager_names_another() {
    let desk = Desk::new();
    let add = Add {
        what: "Merge the menu.".to_owned(),
        recommend: "yes".parse().expect("an answer"),
        link: None,
        details: whole(),
        row: None,
        button: Some(merge(12, 'a')),
        unlike: Vec::new(),
    };
    let added =
        Desk::ask::<AddRoute, _>(desk.sending.clone(), BOSS, &add).expect("an item");
    assert_eq!(added.button, Some(merge(12, 'a')));
    assert_eq!(
        added.link,
        Some(Link::PullRequest(PR.parse().expect("a PR")))
    );

    let edit = |what: Option<&str>, button, no_button| {
        let edit = Edit {
            n: 1,
            what: what.map(str::to_owned),
            recommend: None,
            details: Draft::default(),
            row: None,
            button,
            no_button,
        };
        Desk::ask::<EditRoute, _>(desk.sending.clone(), BOSS, &edit).expect("an edit")
    };
    assert_eq!(
        edit(Some("Merge the new menu."), None, false).button,
        Some(merge(12, 'a'))
    );
    let moved = edit(None, Some(merge(12, 'b')), false);
    assert_eq!(moved.button, Some(merge(12, 'b')));

    let opened = Mailroom::open(&desk.folder.path().join("messages")).expect("the log");
    let kept: Vec<_> = opened
        .awaited_items()
        .map(|item| item.button.clone())
        .collect();
    assert_eq!(kept, [moved.button]);

    assert_eq!(edit(None, None, true).button, None);
}

/// Break: leave out the check, and an item that ends with one pull request merges another.
#[test]
fn a_button_about_something_else_than_its_item_is_refused() {
    let desk = Desk::new();
    let add = |link: Option<&str>, button| {
        let add = Add {
            what: "Merge the menu.".to_owned(),
            recommend: "yes".parse().expect("an answer"),
            link: link.map(|link| Link::PullRequest(link.parse().expect("a PR"))),
            details: whole(),
            row: None,
            button,
            unlike: desk.listed(BOSS),
        };
        Desk::ask::<AddRoute, _>(desk.sending.clone(), BOSS, &add).map(|item| item.n)
    };
    let other = "the button is about https://github.com/ada/company/pull/16, and the item ends with";
    let refused = add(Some(PR), Some(merge(16, 'a'))).expect_err("another PR");
    assert_eq!(refused, format!("{other} {PR}"));

    assert_eq!(add(Some(PR), None), Ok(1));
    assert_eq!(add(None, None), Ok(2));
    for (n, ends) in [(1, PR), (2, "nothing")] {
        let edit = Edit {
            n,
            what: None,
            recommend: None,
            details: Draft::default(),
            row: None,
            button: Some(merge(16, 'a')),
            no_button: false,
        };
        let refused = Desk::ask::<EditRoute, _>(desk.sending.clone(), BOSS, &edit)
            .expect_err("another PR");
        assert_eq!(refused, format!("{other} {ends}"));
    }
}

/// Break: check the item's texts alone, and a workflow's input takes a key into the log.
#[test]
fn a_button_that_holds_a_credential_is_refused() {
    let desk = Desk::new();
    let sending = Sending {
        secrets: Arc::new(Password),
        ..desk.sending.clone()
    };
    let add = Add {
        what: "Start the release.".to_owned(),
        recommend: "yes".parse().expect("an answer"),
        link: None,
        details: whole(),
        row: None,
        button: Some(Act::StartWorkflow {
            repo: "ada/company".parse().expect("a repository"),
            workflow: "release.yml".parse().expect("a workflow's file"),
            branch: "main".to_owned(),
            head: "a".repeat(40).parse().expect("a sha"),
            inputs: [("key".to_owned(), "hunter2".to_owned())].into(),
        }),
        unlike: Vec::new(),
    };
    let refused =
        Desk::ask::<AddRoute, _>(sending, BOSS, &add).expect_err("a credential");
    assert!(refused.contains("a password"), "{refused}");
    assert_eq!(desk.listed(BOSS), Vec::<u32>::new());
}

/// A later `co` may write an act this one has no name for. Break: read it as an error, and the daemon doesn't start.
#[test]
fn an_item_whose_button_is_of_an_unknown_kind_reads_without_one() {
    let line = r#"{"n":1,"by":"local_boss","at":"2026-12-18T12:00:00+00:00","what":"Merge the menu.","recommend":"yes","button":{"does":"water_the_plants","pots":3}}"#;
    let item: Awaited = serde_json::from_str(line).expect("an item");
    assert_eq!((item.n, item.button), (1, None));
}

/// PR 13 merged, PR 14 does not read. Break: log the item before the read, and one that nothing ends stands there; or
/// leave the item's own sentence unmeasured.
#[test]
fn an_item_nothing_would_end_or_of_no_one_short_line_is_not_added() {
    let desk = Desk::new();
    let pr = |number: u32| format!("https://github.com/ada/company/pull/{number}");
    let over = ended(RunStand::default(), "success");
    desk.runs.lock().expect("the runs").insert(5, over);
    let long = "a".repeat(LONGEST_TEXT + 1);
    for (what, on, said) in [
        ("Merge it.", Some(pr(13)), "was merged by ada already"),
        ("Merge it.", Some(pr(14)), "did not read on GitHub"),
        ("Start it.", Some(RUN.to_owned()), "ended: success already"),
        (
            "Start it.",
            Some(RUN.replace("/5", "/6")),
            "did not read on GitHub",
        ),
        ("Merge it.\nThen rest.", None, "one line"),
        ("Merge it.\u{2028}Then rest.", None, "one line"),
        (long.as_str(), None, "say it shorter"),
        ("  ", None, "empty"),
    ] {
        let refused = desk.add(BOSS, what, on.as_deref()).expect_err("a refusal");
        assert!(refused.contains(said), "{refused}");
    }
    assert_eq!(desk.listed(BOSS), Vec::<u32>::new());
}

/// PR 15 is open at the read before its item logs and merged at the next. Break: leave out the read after the add, and
/// the item stays until the daemon's next start.
#[test]
fn a_pr_that_merged_while_its_item_was_added_takes_it_off_and_tells_its_manager() {
    let desk = Desk::new();
    let pr = "https://github.com/ada/company/pull/15";
    assert_eq!(desk.add(BOSS, "Merge the menu.", Some(pr)), Ok(1));
    assert_eq!(desk.listed(BOSS), Vec::<u32>::new());
    let told: Vec<(String, Wake)> = desk.room.read(|mailroom| {
        let unread = mailroom.inbox(BOSS).unread();
        unread
            .map(|sent| (sent.text.clone(), sent.wakes()))
            .collect()
    });
    let text = format!(
        "{pr} was merged by ada at {}. Off the owner's list:\n- 1: Merge the menu.",
        desk.at()
    );
    assert_eq!(told, [(text, Wake::Now)]);
}

/// The run an item waits on in these tests.
const RUN: &str = "https://github.com/ada/company/actions/runs/5";

/// A desk whose manager's one item waits on [`RUN`], and what GitHub says of the run.
trait Runs {
    /// The desk, the run standing as `now` when the item was added.
    fn on_run(now: RunStand) -> Self;

    /// Reads the run again, as it stands `now`; what is on the list then, and what the manager reads of it.
    fn moved(&self, now: RunStand) -> (Vec<u32>, Vec<(String, Wake)>);
}

impl Runs for Desk {
    fn on_run(now: RunStand) -> Desk {
        let desk = Desk::new();
        desk.runs.lock().expect("the runs").insert(5, now);
        assert_eq!(desk.add(BOSS, "Start it.", Some(RUN)), Ok(1));
        assert_eq!(desk.listed(BOSS), [1]);
        desk
    }

    fn moved(&self, now: RunStand) -> (Vec<u32>, Vec<(String, Wake)>) {
        let run = RUN.parse().expect("a run");
        self.room
            .run_moved(&run, &now, self.at())
            .expect("an append");
        let unread = self.room.read(|mailroom| {
            let unread = mailroom.inbox(BOSS).unread();
            unread
                .map(|sent| (sent.id, sent.text.clone(), sent.wakes()))
                .collect::<Vec<_>>()
        });
        let ids: Vec<MessageId> = unread.iter().map(|(id, ..)| *id).collect();
        if !ids.is_empty() {
            Desk::ask::<ReadRoute, _>(self.reading.clone(), BOSS, &ids).expect("a read");
        }
        (
            self.listed(BOSS),
            unread
                .into_iter()
                .map(|(_, text, wake)| (text, wake))
                .collect(),
        )
    }
}

/// A run that waits for an approval, after the approvals of `approved` and the rejections of `rejected`.
fn waiting(approved: &[&str], rejected: &[&str]) -> RunStand {
    RunStand {
        waits: true,
        ..going(approved, rejected)
    }
}

/// [`waiting`]'s run, waiting for nobody.
fn going(approved: &[&str], rejected: &[&str]) -> RunStand {
    let logins = |by: &[&str]| by.iter().map(|&login| login.to_owned()).collect();
    RunStand {
        waits: false,
        approved: logins(approved),
        rejected: logins(rejected),
        ended: None,
    }
}

/// `run`, ended so.
fn ended(run: RunStand, how: &str) -> RunStand {
    RunStand {
        ended: how.parse().ok(),
        ..run
    }
}

/// Break: end the item at the first of two approvals, and the mark goes out while the owner is still waited for; or
/// forget the run at its approval, and nobody hears how it ended; or take every approval for the owner's, and a run
/// somebody else approved reads as his.
#[test]
fn an_approved_run_goes_off_the_list_once_it_waits_no_more_and_its_end_wakes_the_manager()
{
    let desk = Desk::on_run(waiting(&[], &[]));
    assert_eq!(
        desk.moved(waiting(&["ada"], &[])),
        (vec![1], vec![]),
        "a second approval is due"
    );

    let seen = desk.at();
    let approved = format!(
        "{RUN} was approved by bo, seen at {seen}. Off the owner's list:\n- 1: Start it."
    );
    let both = going(&["ada", "bo"], &[]);
    assert_eq!(
        desk.moved(both.clone()),
        (vec![], vec![(approved, Wake::Ride)])
    );
    assert_eq!(desk.moved(both.clone()), (vec![], vec![]), "told once");

    let over = format!("{RUN} ended: failure, seen at {seen}. It was approved by bo.");
    assert_eq!(
        desk.moved(ended(both.clone(), "failure")),
        (vec![], vec![(over, Wake::Now)])
    );
    assert_eq!(
        desk.moved(ended(both, "failure")),
        (vec![], vec![]),
        "told once"
    );
}

/// Break: tell the end alone of a run approved while the daemon was down, and nobody reads who approved it.
#[test]
fn a_run_approved_and_ended_between_two_reads_tells_both() {
    let desk = Desk::on_run(waiting(&[], &[]));
    let (listed, told) = desk.moved(ended(going(&["ada"], &[]), "success"));
    assert_eq!(listed, Vec::<u32>::new());
    let wakes: Vec<Wake> = told.iter().map(|(_, wake)| *wake).collect();
    assert_eq!(wakes, [Wake::Ride, Wake::Now], "{told:?}");
}

/// The run was rejected once and started again, or approved once and waited again, before the item was added. Break:
/// count that answer, and an approval reads as a rejection, or a cancel as an approval; or ask for a new approval of a
/// run that goes on, and one started again, whose approval GitHub does not list anew, stays.
#[test]
fn a_run_rejected_since_its_item_was_added_or_cancelled_unapproved_wakes_the_manager_with_that()
 {
    let rejected = waiting(&[], &["bo"]);
    let approved = waiting(&["bo"], &[]);
    for (added, now, said) in [
        (
            rejected.clone(),
            going(&["ada"], &["bo"]),
            "was approved by ada",
        ),
        (
            rejected.clone(),
            ended(going(&[], &["bo", "ada"]), "failure"),
            "was rejected by ada",
        ),
        (
            rejected,
            ended(going(&[], &["bo"]), "cancelled"),
            "ended: cancelled",
        ),
        (approved.clone(), going(&["bo"], &[]), "was approved by bo"),
        (
            approved,
            ended(going(&["bo"], &[]), "cancelled"),
            "ended: cancelled",
        ),
    ] {
        let (listed, told) = Desk::on_run(added).moved(now);
        assert_eq!(listed, Vec::<u32>::new(), "{said}");
        let [(text, _)] = told.as_slice() else {
            panic!("one message: {told:?}");
        };
        assert!(
            text.starts_with(&format!("{RUN} {said}, seen at ")),
            "{text}"
        );
    }
}

/// Break: take an earlier approval for the news, and an item on a run that goes on ends at once.
#[test]
fn a_run_that_waited_for_nobody_leaves_the_list_with_its_end() {
    let desk = Desk::on_run(going(&["ada"], &[]));
    assert_eq!(desk.moved(going(&["ada"], &[])), (vec![1], vec![]));
    let text = format!(
        "{RUN} ended: success, seen at {}. Off the owner's list:\n- 1: Start it.",
        desk.at()
    );
    assert_eq!(
        desk.moved(ended(going(&["ada"], &[]), "success")),
        (vec![], vec![(text, Wake::Now)])
    );
}

/// The item was added while the run's first jobs still ran, and no event the daemon takes says that a run waits. Break:
/// end it with the run alone, and it stays on the list after the approval.
#[test]
fn an_item_added_before_its_run_waits_ends_with_the_approval() {
    for seen in [vec![], vec![waiting(&["bo"], &[])]] {
        let desk = Desk::on_run(going(&["bo"], &[]));
        for now in seen {
            assert_eq!(desk.moved(now), (vec![1], vec![]));
        }
        let text = format!(
            "{RUN} was approved by ada, seen at {}. Off the owner's list:\n- 1: Start it.",
            desk.at()
        );
        assert_eq!(
            desk.moved(going(&["bo", "ada"], &[])),
            (vec![], vec![(text, Wake::Ride)])
        );
    }
}

impl Desk {
    pub(crate) fn new() -> Desk {
        Desk::limited(StaffLimits::default())
    }

    /// The desk whose members never take what `limits` lists.
    pub(crate) fn limited(limits: StaffLimits) -> Desk {
        let folder = tempfile::tempdir().expect("a folder");
        let history = History {
            tasks: "9a8b7c".into(),
            log: Vec::new(),
        };
        let mailroom =
            Mailroom::start(&folder.path().join("messages"), &history, start().into())
                .expect("a start");
        let room = Arc::new(Room::of(mailroom));
        let staff: Arc<dyn Staff> = Arc::new(Fixed(Reach {
            directory: Arc::new(directory()),
        }));
        let clock = Arc::new(Hands::at(start()));
        let deliveries = Deliveries::open(
            folder.path().join(Deliveries::FILE),
            folder.path().join("projects"),
        );
        let runs: Arc<Mutex<BTreeMap<u64, RunStand>>> = Arc::default();
        let files = Files::beside(folder.path());
        Desk {
            folder,
            sending: Sending {
                room: Arc::clone(&room),
                staff: Arc::clone(&staff),
                secrets: Arc::new(NoSecret),
                settlements: Arc::new(Prs {
                    runs: Arc::clone(&runs),
                    ..Prs::default()
                }),
                hearing: Arc::new(Unasked),
                clock: clock.clone(),
                settings: settings(limits),
            },
            reading: Reading {
                room: Arc::clone(&room),
                staff,
                owing: Arc::new(OwesNone),
                deliveries: Arc::new(deliveries),
                files,
                clock: clock.clone(),
            },
            room,
            clock,
            runs,
        }
    }

    /// `who`'s ask on route `R`, answered by `answer` as the wire carries it.
    pub(crate) fn ask<R: Route, A: Answer<R> + 'static>(
        answer: A,
        who: &'static str,
        ask: &R::Ask,
    ) -> Result<R::Answer, String>
    where
        R::Ask: Serialize,
        R::Answer: DeserializeOwned,
    {
        let served = Served::<R, _>::of(answer, Arc::new(As(who)));
        let ask = to_raw_value(ask).expect("an ask");
        match served.handle(&CALLER, R::NAME, &ask) {
            Reply::Answer(answer) => {
                Ok(serde_json::from_str(answer.get()).expect("an answer"))
            }
            Reply::Refused(reason) => Err(reason),
        }
    }

    /// `from`'s ask to `to` that words answer, its id.
    pub(crate) fn send(&self, from: &'static str, to: &str, text: &str) -> MessageId {
        self.asked(from, to, text, AnsweredBy::Words)
    }

    /// `from`'s ask to `to` that `by` answers, its id.
    pub(crate) fn asked(
        &self,
        from: &'static str,
        to: &str,
        text: &str,
        by: AnsweredBy,
    ) -> MessageId {
        let outgoing = Outgoing {
            address: to.to_owned(),
            text: text.to_owned(),
            kind: Kind::Ask(by),
            about: None,
        };
        Desk::ask::<SendRoute, _>(self.sending.clone(), from, &outgoing)
            .expect("a send")
            .id
    }

    /// `from`'s notice to `to`, its id.
    pub(crate) fn notice(&self, from: &'static str, to: &str, text: &str) -> MessageId {
        let outgoing = Outgoing {
            address: to.to_owned(),
            text: text.to_owned(),
            kind: Kind::Notice,
            about: None,
        };
        Desk::ask::<SendRoute, _>(self.sending.clone(), from, &outgoing)
            .expect("a notice")
            .id
    }

    /// LEAD's merge line for `pr`, sent to ME.
    pub(crate) fn merge_line(&self, pr: &str) -> SentTo {
        self.lines(line_for(pr)).expect("a merge line")
    }

    /// LEAD's merge line that asks `merge`, sent to ME, or why it is refused.
    fn lines(&self, merge: MergeAsk) -> Result<SentTo, String> {
        let line = Outgoing {
            address: "me".to_owned(),
            text: format!("Merge {}.", merge.pr),
            kind: Kind::Ask(AnsweredBy::Merge(merge)),
            about: None,
        };
        Desk::ask::<SendRoute, _>(self.sending.clone(), LEAD, &line)
    }

    /// The files that go with an answer.
    pub(crate) fn files(&self) -> Files {
        Files::beside(self.folder.path())
    }

    pub(crate) fn resolving(&self) -> Resolving {
        Resolving {
            sending: self.sending.clone(),
            files: AnswerFiles {
                files: self.files(),
                judges: Arc::new(Screened::sample()).judges(),
            },
            words: Arc::new(Words::open(
                &self.folder.path().join("words"),
                Arc::new(Everybody),
                self.sending.settings.clone(),
                self.clock.clone(),
            )),
        }
    }

    pub(crate) fn resolve(
        &self,
        who: &'static str,
        resolve: Resolve,
    ) -> Result<Resolved, String> {
        Desk::ask::<ResolveRoute, _>(self.resolving(), who, &resolve)
    }

    /// The message `who`'s `resolve` sent, which resolved the ask it names.
    pub(crate) fn resolved(&self, who: &'static str, resolve: Resolve) -> SentTo {
        match self.resolve(who, resolve) {
            Ok(Resolved::Sent(sent)) => sent,
            other => panic!("no message sent: {other:?}"),
        }
    }

    pub(crate) fn gate(&self, who: &'static str, gate: Gate) -> Result<Gating, String> {
        Desk::ask::<GateRoute, _>(self.sending.clone(), who, &gate)
    }

    fn self_merge(
        &self,
        who: &'static str,
        switch: SelfMergeSwitch,
    ) -> Result<SelfMerge, String> {
        Desk::ask::<SelfMergeSwitchRoute, _>(self.sending.clone(), who, &switch)
    }

    fn hold(&self, who: &'static str, reason: &str) -> Result<(), String> {
        self.hold_for(who, reason, None)
    }

    /// `who`'s hold, for the `finding` of another member.
    fn hold_for(
        &self,
        who: &'static str,
        reason: &str,
        finding: Option<Finding>,
    ) -> Result<(), String> {
        let hold = HoldPr {
            pr: PR.parse().expect("a pull request"),
            reason: reason.to_owned(),
            finding,
        };
        Desk::ask::<HoldRoute, _>(self.sending.clone(), who, &hold)
    }

    /// Who `who`'s word lets the pull request go for, or why it does not.
    fn unhold(&self, who: &'static str) -> Result<Vec<String>, String> {
        self.unhold_by(who, None)
    }

    /// The same, with the message `yes` of the member whose finding it is.
    fn unhold_by(
        &self,
        who: &'static str,
        yes: Option<MessageId>,
    ) -> Result<Vec<String>, String> {
        let pr = PR.parse().expect("a pull request");
        let ended = Desk::ask::<UnholdRoute, _>(
            self.sending.clone(),
            who,
            &UnholdPr { pr, yes },
        )?;
        Ok(ended.into_iter().map(|hold| hold.by).collect())
    }

    /// The holds on the pull request, each by its member and its reason.
    fn holds(&self) -> Vec<(String, String)> {
        let prs = vec![PR.parse().expect("a pull request")];
        let holds = Desk::ask::<HoldsRoute, _>(self.sending.clone(), ME, &prs)
            .expect("the holds");
        holds
            .into_iter()
            .map(|HeldPr { by, reason, .. }| (by, reason))
            .collect()
    }

    /// `who`'s open items once it read every message to it.
    pub(crate) fn open(&self, who: &'static str) -> Vec<Item> {
        let unread: Vec<MessageId> = self
            .room
            .read(|mailroom| mailroom.inbox(who).unread().map(|sent| sent.id).collect());
        if !unread.is_empty() {
            Desk::ask::<ReadRoute, _>(self.reading.clone(), who, &unread)
                .expect("a read");
        }
        Desk::ask::<OpenRoute, _>(self.reading.clone(), who, &()).expect("the queue")
    }

    /// The log's folder.
    pub(crate) fn messages(&self) -> PathBuf {
        self.folder.path().join("messages")
    }

    pub(crate) fn at(&self) -> At {
        self.clock.now().into()
    }

    pub(crate) fn wind(&self, by: SignedDuration) {
        self.clock.pass(by);
    }
}

/// `id`, asked by the lead at `at`, as `queue.open` names it.
fn lead_s(id: MessageId, at: At) -> Item {
    Item::Ask {
        id,
        from: member_name("lead-1"),
        at,
        review: None,
        left: Vec::new(),
    }
}

/// Break: filter `queue.open`'s asks on nothing, and the three asks older than the gate keep each turn from ending.
/// Break: hold a step on an ask, and what its member read refuses its next command.
#[test]
fn asks_older_than_the_gate_hold_nothing_and_their_member_is_told_them_once_by_id_and_sender()
 {
    let desk = Desk::new();
    let older: Vec<MessageId> = ["the first secret plan", "the second", "the third"]
        .iter()
        .map(|text| desk.send(LEAD, "me", text))
        .collect();
    assert_eq!(desk.open(ME), [], "no gate: an ask read holds nothing");

    let gating = desk.gate(BOSS, Gate::On).expect("the manager's gate");
    assert_eq!(
        gating.told,
        [Listed {
            member: "me".to_owned(),
            asks: 3,
        }]
    );
    let notice = desk.room.read(|mailroom| {
        let unread: Vec<_> = mailroom.inbox(ME).unread().cloned().collect();
        assert_eq!(unread.len(), 1, "{unread:?}");
        unread[0].clone()
    });
    assert_eq!(notice.sender, "co-watch");
    for id in &older {
        assert!(
            notice.text.contains(&format!("- {id} from lead-1")),
            "{}",
            notice.text
        );
    }
    assert!(
        !notice.text.contains("secret plan"),
        "the notice carries no ask's text: {}",
        notice.text
    );
    assert_eq!(
        desk.open(ME),
        [],
        "read, the notice holds nothing, nor the three older asks"
    );

    let new = desk.send(LEAD, "me", "a new one");
    let open = desk.open(ME);
    assert_eq!(open, [lead_s(new, desk.at())]);
    assert!(
        open.iter()
            .all(|ask| ask.holds_a_turn() && !ask.holds_a_step())
    );
}

/// An ask for the verdict on one pull request names it with its sender, whatever its text says; the merge of that pull
/// request answers a merge line. Breaks: name the review of a merge line, and a verdict answers it; or go by the text's
/// link in an ask for words, or of the watcher.
#[test]
fn an_open_ask_names_the_review_that_answers_it() {
    let desk = Desk::new();
    desk.gate(BOSS, Gate::On).expect("the manager's gate");
    let pr: PullRequestRef = PR.parse().expect("a pull request");
    let other: PullRequestRef = "https://github.com/ada/company/pull/13"
        .parse()
        .expect("a pull request");
    let verdict = |pr: &PullRequestRef| AskedAct::Verdict(pr.clone().into());
    let judge = |acts: Vec<AskedAct>| {
        desk.asked(LEAD, "me", "Is it right?", AnsweredBy::Acts(acts))
    };
    judge(vec![verdict(&pr)]);
    judge(vec![verdict(&pr), verdict(&other)]);
    desk.send(LEAD, "me", &format!("Which test of {PR} shows it?"));
    desk.merge_line(PR);
    let watchers = Sent {
        sender: WATCHER.to_owned(),
        name: WATCHER.to_owned(),
        asks_back: true,
        ..desk
            .room
            .logged(desk.send(LEAD, "me", &format!("Nobody can review {PR}.")))
    };
    let id = watchers.id.next();
    desk.room
        .append(
            |_| Ok::<_, Never>((vec![Record::Sent(Sent { id, ..watchers })], ())),
            |_, ()| (),
        )
        .expect("the watcher's ask");

    let reviews: Vec<Option<ReviewAsk>> = desk
        .open(ME)
        .into_iter()
        .map(|item| match item {
            Item::Ask { review, .. } => review,
            other => panic!("no ask: {other:?}"),
        })
        .collect();
    let asked = ReviewAsk {
        pr,
        sender: LEAD.to_owned(),
    };
    assert_eq!(reviews, [Some(asked), None, None, None, None, None]);
}

/// PR 15 is open at the read before its line logs and merged at the next. Break: drop the read after the line, and it
/// stands in its reader's queue for good.
#[test]
fn a_merge_line_whose_pull_request_merges_while_it_logs_is_answered() {
    let desk = Desk::new();
    desk.gate(BOSS, Gate::On).expect("the manager's gate");
    let line = desk.merge_line("https://github.com/ada/company/pull/15");
    assert_eq!(desk.open(ME), []);
    assert!(desk.room.read(|mailroom| mailroom.answered(line.id)));
    let told = format!(
        "https://github.com/ada/company/pull/15 merged at {}.",
        "c".repeat(40)
    );
    let heard = desk.room.read(|mailroom| {
        let inbox = mailroom.inbox(LEAD);
        inbox
            .unread()
            .map(|sent| sent.text.clone())
            .collect::<Vec<String>>()
    });
    assert_eq!(heard, [told]);
}

/// Break: gate by the ask's moment, and an ask logged in the gate's own second, before it, holds steps.
#[test]
fn an_ask_in_the_gate_s_own_second_but_logged_before_it_holds_nothing() {
    let desk = Desk::new();
    desk.send(LEAD, "me", "same second");
    desk.gate(BOSS, Gate::On).expect("the manager's gate");
    assert_eq!(desk.open(ME), []);
}

/// Break: drop the reply from the answer, and the ask stays in the queue.
#[test]
fn an_answer_to_the_ask_s_sender_clears_it_and_another_address_is_refused() {
    let desk = Desk::new();
    desk.gate(BOSS, Gate::On).expect("the manager's gate");
    let ask = desk.send(LEAD, "me", "which base?");
    assert_eq!(desk.open(ME), [lead_s(ask, desk.at())]);

    let refused = desk
        .resolve(ME, re(ask, "other"))
        .expect_err("not its sender");
    assert_eq!(
        refused,
        format!("{ask} came from lead-1, not other: answer it to its sender")
    );

    let sent = desk.resolved(ME, re(ask, "lead-1"));
    assert_eq!(desk.open(ME), []);
    assert_eq!(
        sent.to.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(),
        ["lead-1"]
    );
    assert!(desk.room.read(|mailroom| mailroom.answered(ask)));
    assert_eq!(desk.open(LEAD), [], "an answer asks its recipient nothing");
}

/// An answer to an ask goes to its sender though that member is off, so the ask closes for the one who answers.
///
/// Break: refuse an answer like any other message, and the ask holds its answerer's steps for good.
#[test]
fn an_answer_to_a_member_that_is_off_closes_its_ask() {
    let desk = Desk::limited(StaffLimits {
        limits: vec![Limit {
            member: member_name("lead-1"),
            never: Never::Anything,
            reason: "a test".to_owned(),
        }],
        ..StaffLimits::default()
    });
    desk.gate(BOSS, Gate::On).expect("the manager's gate");
    let ask = desk.send(LEAD, "me", "which base?");
    assert!(matches!(
        desk.resolve(ME, re(ask, "lead-1")),
        Ok(Resolved::Sent(_))
    ));
    assert_eq!(desk.open(ME), []);
}

/// The answer "main" to `item`, addressed to `to`.
pub(crate) fn re(item: MessageId, to: &str) -> Resolve {
    Resolve::Re {
        item,
        to: to.to_owned(),
        text: "main".to_owned(),
        notice: false,
        ask: None,
        files: Vec::new(),
        about: None,
    }
}

/// An ask of a session that left the staff is answered to the member that has its name now, by that name or by the old
/// id. Break: answer to the ask's sender alone, and both addresses are refused.
#[test]
fn an_answer_to_a_session_that_left_reaches_the_member_with_its_name() {
    let desk = Desk::new();
    desk.gate(BOSS, Gate::On).expect("the manager's gate");
    for to in ["other", BEFORE] {
        // Each ask has its own words: the same words again would be the earlier ask, sent twice.
        let ask = desk.send(BEFORE, "me", &format!("which base? ({to})"));
        let refused = desk
            .resolve(ME, re(ask, "lead-1"))
            .expect_err("not its sender");
        assert_eq!(
            refused,
            format!("{ask} came from other, not lead-1: answer it to its sender")
        );
        let sent = desk.resolved(ME, re(ask, to));
        let reached: Vec<&str> = sent.to.iter().map(|r| r.session.as_str()).collect();
        assert_eq!(reached, [OTHER], "to {to}");
        assert_eq!(desk.open(ME), [], "to {to}");
    }
}

/// With no member of the sender's name but the one that answers, the answer is logged to the sender, and says that no
/// member reads it. Break: resolve the sender as an address, and the ask can never be closed; or send it to the
/// answering member, whose own words then wait in its inbox.
#[test]
fn an_answer_no_other_member_can_get_is_logged_to_its_sender_and_closes_the_ask() {
    let desk = Desk::new();
    desk.gate(BOSS, Gate::On).expect("the manager's gate");
    for (from, who, name) in [(GONE, ME, "gone"), (BEFORE, OTHER, "other")] {
        let ask = desk.send(from, who, "which base?");
        let sent = desk.resolved(who, re(ask, name));
        let [to] = sent.to.as_slice() else {
            panic!("one recipient: {sent:?}");
        };
        assert_eq!((to.session.as_str(), to.rang), (from, false));
        assert_eq!(
            to.deaf.as_deref(),
            Some("off the staff: no member reads it")
        );
        assert_eq!(desk.open(who), [], "{name}");
        assert!(desk.room.read(|mailroom| mailroom.answered(ask)));
    }
}

/// Break: compare the taker with the ask's sender alone, and the member with the sender's name is handed its own ask.
#[test]
fn an_ask_of_a_session_that_left_is_not_handed_to_the_member_with_its_name() {
    let desk = Desk::new();
    desk.gate(BOSS, Gate::On).expect("the manager's gate");
    let ask = desk.send(BEFORE, "me", "which base?");
    let hand = Resolve::Hand {
        item: ask,
        to: member_name("other"),
        text: "yours".to_owned(),
    };
    let refused = desk.resolve(ME, hand).expect_err("its sender's heir");
    assert!(
        refused.starts_with(&format!("other sent {ask}: answer it instead")),
        "{refused}"
    );
}

/// Break: name both by name alone, and the refusal reads "came from other, not other".
#[test]
fn a_refused_answer_tells_two_sessions_of_one_name_apart_by_their_ids() {
    let desk = Desk::new();
    desk.gate(BOSS, Gate::On).expect("the manager's gate");
    let ask = desk.send(NAMESAKE, "me", "which base?");
    let refused = desk
        .resolve(ME, re(ask, "other"))
        .expect_err("its sender's namesake");
    assert_eq!(
        refused,
        format!(
            "{ask} came from other, session {NAMESAKE}, not session {OTHER}: answer it to its sender's session"
        )
    );
    let sent = desk.resolved(ME, re(ask, NAMESAKE));
    assert_eq!(sent.to[0].session.as_str(), NAMESAKE);
}

/// An acknowledgement, `--re` with `--notice`, closes its ask for an act and rides with the asker's next wake, where an
/// answer without it prompts. Break: send the acknowledgement as an ask, and it prompts the asker.
#[test]
fn an_acknowledgement_closes_its_ask_and_rides_and_a_plain_answer_prompts() {
    let desk = Desk::new();
    desk.gate(BOSS, Gate::On).expect("the manager's gate");
    let noted = |item, notice| Resolve::Re {
        item,
        to: "lead-1".to_owned(),
        text: "noted".to_owned(),
        notice,
        ask: None,
        files: Vec::new(),
        about: None,
    };

    let take = AskedAct::Take("T-0001/Menu".parse().expect("a row"));
    let first = desk.asked(LEAD, "me", "Take it.", AnsweredBy::Acts(vec![take]));
    let acknowledged = desk.resolved(ME, noted(first, true));
    assert_eq!(desk.open(ME), [], "the acknowledgement closes the ask");
    assert!(desk.room.read(|mailroom| mailroom.answered(first)));
    let acknowledgement = desk.room.logged(acknowledged.id);
    assert_eq!(acknowledgement.wakes(), Wake::Ride);
    assert!(
        !acknowledgement.prompts() && acknowledgement.answer && acknowledgement.notice
    );

    let second = desk.send(LEAD, "me", "which base?");
    let answer = desk.room.logged(desk.resolved(ME, noted(second, false)).id);
    assert_eq!(answer.wakes(), Wake::Now);
    assert!(answer.prompts());
}

/// Break: send the hand as an answer, and the ask leaves no trace in the taker's queue.
#[test]
fn a_hand_moves_the_ask_to_the_member_who_takes_it() {
    let desk = Desk::new();
    desk.gate(BOSS, Gate::On).expect("the manager's gate");
    let ask = desk.send(LEAD, "me", "review 9");
    let hand = |to: &str| Resolve::Hand {
        item: ask,
        to: member_name(to),
        text: "yours: you own the file".to_owned(),
    };
    let refusals = ["developer", "me", "lead-1", "nobody"]
        .map(|to| desk.resolve(ME, hand(to)).expect_err(to));
    assert!(
        refusals[0].contains("names no one member of the staff"),
        "{}",
        refusals[0]
    );
    assert_eq!(refusals[1], format!("{ask} is your own ask already"));
    assert!(
        refusals[2].starts_with(&format!("lead-1 sent {ask}: answer it instead")),
        "{}",
        refusals[2]
    );
    assert!(
        refusals[3].contains("no member, session name or role"),
        "{}",
        refusals[3]
    );
    assert_eq!(
        desk.open(ME),
        [lead_s(ask, desk.at())],
        "a refused hand leaves the ask"
    );

    let handed = desk.resolved(ME, hand("other"));
    assert_eq!(desk.open(ME), []);
    let taken = Item::Ask {
        id: handed.id,
        from: member_name("me"),
        at: desk.at(),
        review: None,
        left: Vec::new(),
    };
    assert_eq!(desk.open(OTHER), [taken]);
    assert_eq!(
        desk.open(LEAD),
        [],
        "the lead's ask is not answered by a hand"
    );
    assert!(!desk.room.read(|mailroom| mailroom.answered(ask)));
}

/// Break: drop `came` for a park's event, and each parked ask stays out for good.
#[test]
fn a_park_returns_the_ask_at_its_awaited_answer_or_its_pr_s_settle() {
    let desk = Desk::new();
    desk.gate(BOSS, Gate::On).expect("the manager's gate");
    let [waits, settles] =
        ["after other answers", "after 12"].map(|text| desk.send(LEAD, "me", text));
    let question = desk.send(ME, "other", "which file?");
    let pr: PullRequestRef = PR.parse().expect("a PR");
    for (item, until) in [
        (waits, Until::Answer(question)),
        (settles, Until::Settled(pr.clone())),
    ] {
        let park = Resolve::Park {
            item,
            until: until.clone(),
            reason: "it waits".to_owned(),
        };
        assert_eq!(desk.resolve(ME, park), Ok(Resolved::Parked(until)));
    }
    assert_eq!(desk.open(ME), []);

    let re = Resolve::Re {
        item: question,
        to: "me".to_owned(),
        text: "inbox.rs".to_owned(),
        notice: false,
        ask: None,
        files: Vec::new(),
        about: None,
    };
    desk.resolved(OTHER, re);
    assert_eq!(desk.open(ME), [lead_s(waits, desk.at())]);

    assert!(
        desk.room
            .settle(&pr, desk.at(), Settling::Closed)
            .expect("a settle")
    );
    assert_eq!(
        desk.open(ME),
        [lead_s(waits, desk.at()), lead_s(settles, desk.at())]
    );
}

/// Breaks: write no notice with the park, and the asker waits without a word; read a row's name without its task, and an
/// ask waits for a row of no plan.
#[test]
fn a_park_until_a_plans_need_tells_the_asker_why_and_comes_back_with_how_it_stands() {
    let desk = Desk::new();
    desk.gate(BOSS, Gate::On).expect("the manager's gate");
    let items =
        ["the row", "the answer", "the release"].map(|text| desk.send(LEAD, "me", text));
    let needs = ["T-0002 Menu", "Q-0007 yes", "release:acme/web@v1.2"];
    let heard = desk
        .room
        .read(|mailroom| mailroom.traffic().reached(LEAD))
        .len();
    for (item, need) in items.into_iter().zip(needs) {
        let until: Until = need.parse().expect("a need");
        assert_eq!(until.to_string(), need);
        let park = Resolve::Park {
            item,
            until: until.clone(),
            reason: "It decides which base.".to_owned(),
        };
        assert_eq!(desk.resolve(ME, park), Ok(Resolved::Parked(until)));
    }
    assert_eq!(desk.open(ME), []);
    let texts = |member: &str| -> Vec<String> {
        let reached = desk
            .room
            .read(|mailroom| mailroom.traffic().reached(member));
        reached
            .into_iter()
            .map(|id| desk.room.logged(id).text)
            .collect()
    };
    let reached = desk.room.read(|mailroom| mailroom.traffic().reached(LEAD));
    let told = reached
        .into_iter()
        .nth(heard)
        .expect("the word to the asker");
    assert!(!desk.room.logged(told).prompts(), "it asks nothing");
    assert_eq!(
        texts(LEAD)[heard],
        format!(
            "me answers {} later: It decides which base.\nIt waits for T-0002 Menu and comes back to their queue then, so \
             you need not ask again.",
            items[0]
        )
    );

    let stands = [Stands::Done, Stands::Dropped, Stands::Open];
    let needed: Vec<Needed> = needs
        .into_iter()
        .zip(stands)
        .map(|(need, stands)| Needed {
            need: Need::of(need),
            stands,
        })
        .collect();
    desk.room.meet(&needed, desk.at()).expect("the needs");
    assert_eq!(
        desk.open(ME),
        [lead_s(items[0], desk.at()), lead_s(items[1], desk.at())]
    );
    let back = texts(ME);
    let back: Vec<&String> = back
        .iter()
        .filter(|text| text.contains("Back in your queue"))
        .collect();
    assert_eq!(
        back,
        [
            &format!(
                "`Q-0007 yes` (answered otherwise) never comes. Back in your queue, parked until then: {}.",
                items[1]
            ),
            &format!(
                "`T-0002 Menu` is done. Back in your queue, parked until then: {}.",
                items[0]
            ),
        ]
    );
    for text in [
        "Menu",
        "T-0002 ",
        "soon",
        "2126-12-31",
        "https://github.com/acme/web/releases/tag/untagged-1a",
    ] {
        let refused = text.parse::<Until>().expect_err("no need").to_string();
        assert!(
            refused.starts_with(&format!("{text:?} names nothing a park waits for: ")),
            "{refused}"
        );
    }
}

/// Break: drop the checks before the park's line, and an ask parks for no reason, for a time or until an answer
/// that came.
#[test]
fn a_park_with_no_reason_for_a_time_or_until_an_answer_that_came_is_refused() {
    let desk = Desk::new();
    desk.gate(BOSS, Gate::On).expect("the manager's gate");
    let ask = desk.send(LEAD, "me", "which base?");
    let question = desk.send(ME, "other", "which file?");
    let re = Resolve::Re {
        item: question,
        to: "me".to_owned(),
        text: "inbox.rs".to_owned(),
        notice: false,
        ask: None,
        files: Vec::new(),
        about: None,
    };
    desk.resolved(OTHER, re);
    let park = |until: Until, reason: &str| Resolve::Park {
        item: ask,
        until,
        reason: reason.to_owned(),
    };
    let later = "2126-12-17T18:00:00Z";
    let refused = [
        park(Until::Settled(PR.parse().expect("a PR")), " "),
        // An older `co` still sends a time.
        park(Until::Past(later.to_owned()), "it waits"),
        park(Until::Answer(question), "it waits"),
    ]
    .map(|park| desk.resolve(ME, park).expect_err("refused"));
    assert_eq!(refused[0], "a park needs its reason: why the ask waits");
    assert!(
        refused[1].starts_with(&format!(
            "{later:?} names nothing a park waits for: an ask waits for what `co` sees come, never for a time."
        )),
        "{}",
        refused[1]
    );
    assert_eq!(
        refused[2],
        format!("{question} is answered already: {ask} would wait for nothing")
    );
    assert_eq!(desk.open(ME), [lead_s(ask, desk.at())]);
}

/// Break: drop the read before the park's line, and an ask parks until a PR that merged already or one GitHub did not
/// read, which may never return it; drop the log's check, and one parks until the answer to a message never sent.
#[test]
fn a_park_until_a_settled_or_unread_pr_or_an_unsent_message_is_refused() {
    let desk = Desk::new();
    desk.gate(BOSS, Gate::On).expect("the manager's gate");
    let ask = desk.send(LEAD, "me", "which base?");
    let park = |until: Until| Resolve::Park {
        item: ask,
        until,
        reason: "it waits".to_owned(),
    };
    let pr = |number: u64| PullRequestRef {
        repo: "ada/company".parse().expect("a repo"),
        number,
    };
    let unsent: MessageId = "M-299999".parse().expect("an id");
    let refused = [
        park(Until::Settled(pr(13))),
        park(Until::Settled(pr(14))),
        park(Until::Answer(unsent)),
    ]
    .map(|park| desk.resolve(ME, park).expect_err("refused"));
    assert_eq!(
        refused[0],
        format!(
            "{} is merged or closed already: {ask} would wait for nothing",
            pr(13)
        )
    );
    assert_eq!(
        refused[1],
        format!(
            "{} did not read on GitHub, so a park until it might never return: gh: HTTP 502; park {ask} again \
             once GitHub answers",
            pr(14)
        )
    );
    assert_eq!(
        refused[2],
        format!(
            "{unsent} is in no message of the log: park {ask} until the answer to a message sent"
        )
    );
    assert_eq!(desk.open(ME), [lead_s(ask, desk.at())]);
}

/// Break: fold a hand as before, and a park until the handed ask's answer stays out for good; follow no hand at the
/// park's line, and one logged after the hand waits for an answer that never comes.
#[test]
fn a_park_until_an_ask_handed_on_returns_with_the_answer_to_its_hand() {
    let desk = Desk::new();
    desk.gate(BOSS, Gate::On).expect("the manager's gate");
    let [before, after] = ["ship 9?", "ship 10?"].map(|text| desk.send(LEAD, "me", text));
    let question = desk.send(ME, "other", "does 9 pass?");
    let park = |item: MessageId| Resolve::Park {
        item,
        until: Until::Answer(question),
        reason: "it waits".to_owned(),
    };
    assert_eq!(
        desk.resolve(ME, park(before)),
        Ok(Resolved::Parked(Until::Answer(question)))
    );
    let hand = Resolve::Hand {
        item: question,
        to: member_name("lead-1"),
        text: "yours: you ran it".to_owned(),
    };
    let handed = desk.resolved(OTHER, hand);
    assert_eq!(
        desk.resolve(ME, park(after)),
        Ok(Resolved::Parked(Until::Answer(question)))
    );
    assert_eq!(desk.open(ME), []);

    let re = Resolve::Re {
        item: handed.id,
        to: "other".to_owned(),
        text: "yes".to_owned(),

        notice: false,
        ask: None,
        files: Vec::new(),
        about: None,
    };
    desk.resolved(LEAD, re);
    assert_eq!(
        desk.open(ME),
        [lead_s(before, desk.at()), lead_s(after, desk.at())]
    );
    assert!(desk.room.read(|mailroom| mailroom.answered(question)));
}

/// Breaks: look for an ask by its last sender alone, and who sent it waits for nothing; count it for who handed it on; keep
/// the first hand of two alone; or keep it once the answer came.
#[test]
fn an_ask_handed_on_stays_the_one_of_who_sent_it_until_the_answer() {
    let desk = Desk::new();
    let question = desk.send(ME, "other", "does 9 pass?");
    let waits = |member: &str| -> Vec<MessageId> {
        let asks = desk.room.read(|mailroom| mailroom.awaits(member));
        asks.into_iter().map(|ask| ask.id).collect()
    };
    let hand = |item: MessageId, to: &str| Resolve::Hand {
        item,
        to: member_name(to),
        text: "yours: you ran it".to_owned(),
    };
    let first = desk.resolved(OTHER, hand(question, "lead-1"));
    assert_eq!((waits(ME), waits(OTHER)), (vec![question], vec![]));
    let last = desk.resolved(LEAD, hand(first.id, "boss"));
    assert_eq!((waits(ME), waits(LEAD)), (vec![question], vec![]));
    let re = Resolve::Re {
        item: last.id,
        to: "lead-1".to_owned(),
        text: "yes".to_owned(),
        notice: false,
        ask: None,
        files: Vec::new(),
        about: None,
    };
    desk.resolved(BOSS, re);
    assert_eq!(waits(ME), []);
}

/// Break: drop the check that the awaited message asks an answer, and a park until a notice or an answer never
/// returns; drop the check of the ask itself, and an ask waits for its own answer.
#[test]
fn a_park_until_a_message_that_asks_no_answer_or_the_ask_itself_is_refused() {
    let desk = Desk::new();
    desk.gate(BOSS, Gate::On).expect("the manager's gate");
    let ask = desk.send(LEAD, "me", "which base?");
    let notice = desk.notice(LEAD, "other", "main moved");
    let question = desk.send(ME, "other", "which file?");
    let re = Resolve::Re {
        item: question,
        to: "me".to_owned(),
        text: "inbox.rs".to_owned(),

        notice: false,
        ask: None,
        files: Vec::new(),
        about: None,
    };
    let answer = desk.resolved(OTHER, re).id;
    let park = |answered: MessageId| Resolve::Park {
        item: ask,
        until: Until::Answer(answered),
        reason: "it waits".to_owned(),
    };
    let refused =
        [ask, notice, answer].map(|id| desk.resolve(ME, park(id)).expect_err("refused"));
    assert_eq!(
        refused[0],
        format!(
            "{ask} would wait for its own answer: park it until another ask's answer or a PR"
        )
    );
    for (id, refusal) in [(notice, &refused[1]), (answer, &refused[2])] {
        assert_eq!(
            *refusal,
            format!(
                "{id} asks no answer, so none may come: park {ask} until the answer to an ask"
            )
        );
    }
    assert_eq!(desk.open(ME), [lead_s(ask, desk.at())]);
}

/// Break: drop the read after the park's line, and a PR that merged between the park's check and its line leaves the
/// ask parked until the daemon's next start.
#[test]
fn a_pr_that_settles_while_its_park_logs_returns_the_ask_at_once() {
    let desk = Desk::new();
    desk.gate(BOSS, Gate::On).expect("the manager's gate");
    let ask = desk.send(LEAD, "me", "after 15");
    let pr = PullRequestRef {
        repo: "ada/company".parse().expect("a repo"),
        number: 15,
    };
    let park = Resolve::Park {
        item: ask,
        until: Until::Settled(pr.clone()),
        reason: "it waits".to_owned(),
    };
    assert_eq!(
        desk.resolve(ME, park),
        Ok(Resolved::Parked(Until::Settled(pr.clone())))
    );
    assert_eq!(desk.open(ME), [lead_s(ask, desk.at())]);
    assert!(!desk.room.read(|mailroom| mailroom.waits_on(&pr)));
}

/// Break: look the ask up in any inbox, and another developer clears mine.
#[test]
fn no_member_resolves_another_member_s_ask() {
    let desk = Desk::new();
    desk.gate(BOSS, Gate::On).expect("the manager's gate");
    let ask = desk.send(LEAD, "me", "which base?");
    let tries = [
        Resolve::Hand {
            item: ask,
            to: member_name("lead-1"),
            text: "yours".to_owned(),
        },
        Resolve::Park {
            item: ask,
            until: Until::Settled(PR.parse().expect("a PR")),
            reason: "it waits".to_owned(),
        },
    ];
    for resolve in tries {
        assert_eq!(
            desk.resolve(OTHER, resolve),
            Err(format!("{ask} is no open ask of yours"))
        );
    }
    assert_eq!(desk.open(ME), [lead_s(ask, desk.at())]);
}

/// Break: ask for a manager at the stop, and the member who sees a wrong merge can't end them; ask for none at the
/// start, and anybody lets them go.
#[test]
fn a_manager_alone_lets_lines_merge_by_themselves_and_any_member_ends_it() {
    let desk = Desk::new();
    let stands = || Desk::ask::<SelfMergeRoute, _>(desk.sending.clone(), ME, &());
    let refused = Err(format!(
        "a {} alone lets merge lines merge by themselves",
        called("manager")
    ));
    assert_eq!(desk.self_merge(ME, SelfMergeSwitch::On), refused);
    assert_eq!(stands(), Ok(SelfMerge::Off));

    let on = desk.self_merge(BOSS, SelfMergeSwitch::On);
    assert!(
        matches!(&on, Ok(SelfMerge::On { at, .. }) if *at == desk.at()),
        "{on:?}"
    );
    let records = || desk.room.read(Mailroom::seq);
    let logged = records();
    desk.wind(SignedDuration::from_mins(5));
    assert_eq!(
        desk.self_merge(BOSS, SelfMergeSwitch::On),
        on,
        "it stands since the first"
    );
    assert_eq!(records(), logged);
    assert_eq!(stands(), on);

    assert_eq!(
        desk.self_merge(ME, SelfMergeSwitch::Off),
        Ok(SelfMerge::Off)
    );
    assert_eq!(stands(), Ok(SelfMerge::Off));
    let logged = records();
    assert_eq!(
        desk.self_merge(ME, SelfMergeSwitch::Off),
        Ok(SelfMerge::Off)
    );
    assert_eq!(records(), logged);
}

/// Break: take the manager from the ask, or switch to the same state, and a developer turns the gate off or a manager's
/// second switch logs a line that changes nothing.
#[test]
fn only_a_manager_switches_the_gate_and_a_switch_that_changes_nothing_is_refused() {
    let desk = Desk::new();
    assert_eq!(
        desk.gate(ME, Gate::On),
        Err(format!(
            "the ask gate is a {}'s to switch",
            called("manager")
        ))
    );
    let on = desk.gate(BOSS, Gate::On).expect("the manager's gate");
    assert_eq!(on.at, desk.at());
    let again = desk.gate(BOSS, Gate::On).expect_err("it stands");
    assert_eq!(
        again,
        format!(
            "the ask gate did not switch: the ask gate stands since {} already",
            on.at
        )
    );
    let ask = desk.send(LEAD, "me", "which base?");
    assert_eq!(
        desk.gate(ME, Gate::Off),
        Err(format!(
            "the ask gate is a {}'s to switch",
            called("manager")
        ))
    );

    assert_eq!(
        desk.gate(BOSS, Gate::Off).map(|off| off.told),
        Ok(Vec::new())
    );
    assert_eq!(desk.open(ME), [], "off, the ask holds nothing");
    assert_eq!(
        desk.gate(BOSS, Gate::Off),
        Err("the ask gate did not switch: the ask gate does not stand".to_owned())
    );

    desk.wind(SignedDuration::from_mins(5));
    let later = desk.gate(BOSS, Gate::On).expect("a new gate");
    assert_eq!(later.at, desk.at());
    assert_eq!(
        later.told,
        [Listed {
            member: "me".to_owned(),
            asks: 1,
        }],
        "the ask from the first gate is older than this one"
    );
    let notice = desk.room.read(|mailroom| {
        mailroom
            .inbox(ME)
            .unread()
            .map(|sent| sent.text.clone())
            .collect::<Vec<_>>()
    });
    assert!(
        notice.concat().contains(&format!("- {ask} from lead-1")),
        "{notice:?}"
    );
    assert_eq!(desk.open(ME), []);
}

/// 676 answers in 48 h named a message that was no open ask of the sender's, and were refused. Break: refuse it, or
/// record it as an answer, and another member's ask closes.
#[test]
fn an_answer_to_no_open_ask_of_yours_goes_as_a_plain_message() {
    let desk = Desk::new();
    desk.gate(BOSS, Gate::On).expect("the manager's gate");
    let ask = desk.send(LEAD, "me", "which base?");
    let re = Resolve::Re {
        item: ask,
        to: "lead-1".to_owned(),
        text: "main, I think".to_owned(),
        notice: true,
        ask: None,
        files: Vec::new(),
        about: None,
    };
    let sent = match desk.resolve(OTHER, re) {
        Ok(Resolved::Plain(sent)) => sent,
        other => panic!("no plain message: {other:?}"),
    };
    let logged = desk
        .room
        .read(|mailroom| {
            mailroom
                .inbox(LEAD)
                .unread()
                .find(|logged| logged.id == sent.id)
                .cloned()
        })
        .expect("the message");
    assert_eq!(
        (logged.text.as_str(), logged.notice, logged.answer),
        ("main, I think", true, false)
    );
    assert_eq!(
        desk.open(ME),
        [lead_s(ask, desk.at())],
        "the ask stays its owner's"
    );
}

/// An answer sent twice, as after a call that timed out, is one message. Break: send the second plainly without a look
/// for the first, and the lead gets it again as an open ask.
#[test]
fn the_same_answer_sent_again_is_the_first_one() {
    let desk = Desk::new();
    desk.gate(BOSS, Gate::On).expect("the manager's gate");
    let ask = desk.send(LEAD, "me", "which base?");
    let re = || Resolve::Re {
        item: ask,
        to: "lead-1".to_owned(),
        text: "main".to_owned(),
        notice: false,
        ask: None,
        files: Vec::new(),
        about: None,
    };
    let first = desk.resolved(ME, re());
    desk.wind(SignedDuration::from_secs(60));
    let again = desk.resolved(ME, re());
    assert_eq!(again.id, first.id);
    assert_eq!(desk.open(LEAD), [], "an answer asks nothing");
}

/// An answer to what its reader wrote, here an answer already, closes as it is read. Break: send it as a message of its
/// own, and its reader owes it an answer.
#[test]
fn an_answer_to_its_reader_s_own_message_wakes_the_reader_and_closes_once_read() {
    let desk = Desk::new();
    desk.gate(BOSS, Gate::On).expect("the manager's gate");
    let ask = desk.send(LEAD, "me", "which base?");
    assert_eq!(
        desk.open(ME),
        [lead_s(ask, desk.at())],
        "the question is read"
    );
    let answer = desk.resolved(ME, to_lead(ask, false));
    let thanks = Resolve::Re {
        item: answer.id,
        to: "me".to_owned(),
        text: "the release branch, then".to_owned(),
        notice: false,
        ask: None,
        files: Vec::new(),
        about: None,
    };
    let thanks = desk.resolved(LEAD, thanks);
    assert_eq!(thanks.line, None, "it answers no merge line");
    let thanks = thanks.id;
    let unread =
        Desk::ask::<OpenRoute, _>(desk.reading.clone(), ME, &()).expect("the queue");
    assert!(
        matches!(unread.as_slice(), [item @ Item::Unread { id, wake: Wake::Now, .. }] if *id == thanks && item.holds_a_turn()),
        "{unread:?}"
    );
    assert_eq!(
        desk.open(ME),
        [],
        "read, it holds neither the turn nor a step"
    );
    let logged = desk.room.logged(thanks);
    assert_eq!((logged.follows, logged.closes()), (Some(answer.id), true));

    let order = desk.send(LEAD, "me", "take row 2");
    assert_eq!(
        desk.open(ME),
        [lead_s(order, desk.at())],
        "an order read stays open"
    );
}

/// Break: drop the asker's word on an answer to an open ask, and the lead's new work is left undone.
#[test]
fn an_answer_that_asks_one_back_stays_open_for_its_reader() {
    let desk = Desk::new();
    desk.gate(BOSS, Gate::On).expect("the manager's gate");
    let ask = desk.send(ME, "lead-1", "row 1 is done");
    let back = |item| Resolve::Re {
        item,
        to: "me".to_owned(),
        text: format!("after {item}, take row 2"),
        notice: false,
        ask: Some(AnsweredBy::Words),
        files: Vec::new(),
        about: None,
    };
    let first = desk.resolved(LEAD, back(ask)).id;
    assert_eq!(desk.open(LEAD), [], "it answers the ask");
    assert_eq!(desk.open(ME), [lead_s(first, desk.at())]);
    let logged = desk.room.logged(first);
    assert!(logged.answer && logged.asks_back && logged.summons());
    let done = desk.resolved(ME, to_lead(first, false)).id;
    assert_eq!(desk.open(ME), [], "its answer closes it");
    let second = desk.resolved(LEAD, back(done)).id;
    assert_eq!(desk.open(ME), [lead_s(second, desk.at())]);
}

/// Break: let an answer that asks for an act alone close as it is read, and nobody does the act.
#[test]
fn an_answer_that_asks_for_an_act_stays_open_for_its_reader() {
    let desk = Desk::new();
    desk.gate(BOSS, Gate::On).expect("the manager's gate");
    let ask = desk.send(ME, "lead-1", "row 1 is done");
    let take = AskedAct::Take("T-0001/Menu".parse().expect("a row"));
    let answer = Resolve::Re {
        item: ask,
        to: "me".to_owned(),
        text: "then the next one".to_owned(),
        notice: false,
        ask: Some(AnsweredBy::Acts(vec![take.clone()])),
        files: Vec::new(),
        about: None,
    };
    let answer = desk.resolved(LEAD, answer).id;
    let logged = desk.room.logged(answer);
    assert_eq!(logged.acts, [take]);
    assert!(logged.answer && !logged.asks_back && !logged.closes());
    let open = desk.open(ME);
    assert!(
        matches!(open.as_slice(), [Item::Ask { id, .. }] if *id == answer),
        "{open:?}"
    );
}

/// Breaks: drop the flag from a message that answers nothing, and a verdict ends the question; hand it on as a plain ask.
#[test]
fn a_new_message_may_ask_for_words_and_keeps_that_when_handed_on() {
    let desk = Desk::new();
    desk.gate(BOSS, Gate::On).expect("the manager's gate");
    let question = Outgoing {
        address: "me".to_owned(),
        text: format!("is {PR} the right base?"),
        kind: Kind::Ask(AnsweredBy::Words),
        about: None,
    };
    let sent = Desk::ask::<SendRoute, _>(desk.sending.clone(), LEAD, &question)
        .expect("a question");
    let logged = desk.room.logged(sent.id);
    assert!(logged.wants_words() && logged.prompts() && !logged.closes());
    assert_eq!(logged.sole_verdict(), None, "a verdict is no answer to it");
    assert_eq!(
        desk.open(ME),
        [lead_s(sent.id, desk.at())],
        "it names no review that answers it"
    );
    let hand = Resolve::Hand {
        item: sent.id,
        to: member_name("other"),
        text: "yours".to_owned(),
    };
    let handed = desk.resolved(ME, hand).id;
    assert!(desk.room.logged(handed).wants_words());
}

/// Breaks: drop the acts from the message, and they end nothing; or from the ask as it is handed on.
#[test]
fn an_ask_for_acts_keeps_them_when_handed_on_and_one_from_before_asks_for_words() {
    let desk = Desk::new();
    desk.gate(BOSS, Gate::On).expect("the manager's gate");
    let acts = vec![
        AskedAct::Verdict(PR.parse::<PullRequestRef>().expect("a link").into()),
        AskedAct::Take("T-0001/Menu".parse().expect("a row")),
    ];
    let hand = |item| Resolve::Hand {
        item,
        to: member_name("other"),
        text: "yours".to_owned(),
    };
    let ask = Outgoing {
        address: "me".to_owned(),
        text: "Is it the right base?".to_owned(),
        kind: Kind::Ask(AnsweredBy::Acts(acts.clone())),
        about: None,
    };
    let sent = Desk::ask::<SendRoute, _>(desk.sending.clone(), LEAD, &ask)
        .expect("an ask for acts");
    let logged = desk.room.logged(sent.id);
    assert_eq!(logged.acts, acts);
    assert!(!logged.wants_words() && logged.prompts() && !logged.closes());
    let handed = desk.resolved(ME, hand(sent.id)).id;
    assert_eq!(desk.room.logged(handed).acts, acts);

    let none = Outgoing {
        kind: Kind::Ask(AnsweredBy::Acts(Vec::new())),
        ..ask
    };
    let refused = Desk::ask::<SendRoute, _>(desk.sending.clone(), LEAD, &none);
    assert!(refused.is_err(), "it names no act");

    let before = Sent {
        id: desk.room.read(|mailroom| mailroom.next_id()),
        text: format!("Take {PR}."),
        acts: Vec::new(),
        ..logged
    };
    let id = before.id;
    desk.room.add(vec![Record::Sent(before)]).expect("it logs");
    let handed = desk.resolved(ME, hand(id)).id;
    assert!(desk.room.logged(handed).wants_words());
}

/// Break: send it as an ask that says nothing of its answer.
#[test]
fn an_answer_to_what_its_reader_never_sent_the_caller_says_what_it_asks() {
    let desk = Desk::new();
    desk.gate(BOSS, Gate::On).expect("the manager's gate");
    let elsewhere = desk.send(LEAD, "other", "which base?");
    let refused = desk
        .resolve(ME, to_lead(elsewhere, false))
        .expect_err("it says nothing of its answer");
    assert!(
        refused.contains("--notice") && refused.contains("--verdict"),
        "{refused}"
    );
    let asks = Resolve::Re {
        item: elsewhere,
        to: "lead-1".to_owned(),
        text: "main".to_owned(),
        notice: false,
        ask: Some(AnsweredBy::Words),
        files: Vec::new(),
        about: None,
    };
    let sent = match desk.resolve(ME, asks) {
        Ok(Resolved::Plain(sent)) => sent,
        other => panic!("no message of its own: {other:?}"),
    };
    let mine = Item::Ask {
        id: sent.id,
        from: member_name("me"),
        at: desk.at(),
        review: None,
        left: Vec::new(),
    };
    assert_eq!(desk.open(LEAD), [mine]);
}

#[test]
fn an_answer_that_is_a_notice_and_asks_one_back_is_refused() {
    let desk = Desk::new();
    let ask = desk.send(LEAD, "me", "which base?");
    let refused = desk
        .resolve(ME, to_lead(ask, true))
        .expect_err("both at once");
    assert!(refused.contains("a notice asks nothing back"), "{refused}");
}

/// A merge line stands by itself, so that its pull request's merge alone ends it. Break: take one as an answer.
#[test]
fn an_answer_that_is_a_merge_line_is_refused() {
    let desk = Desk::new();
    let mut answer = to_lead(desk.send(LEAD, "me", "which base?"), false);
    if let Resolve::Re { ask, .. } = &mut answer {
        *ask = Some(AnsweredBy::Merge(line_for(PR)));
    }
    let refused = desk.resolve(ME, answer).expect_err("a merge line");
    assert!(refused.contains("a message of its own"), "{refused}");
}

/// Breaks: log the line before its pull request is read, and its author hears of a merge that another message tells it of;
/// leave out the head, and nobody looks at what merged in place of the head that the line names.
#[test]
fn a_merge_line_for_a_pull_request_that_is_over_is_refused_and_reaches_nobody() {
    let desk = Desk::new();
    let pr = |number: u64| format!("https://github.com/ada/company/pull/{number}");
    let commit = "c".repeat(40);
    let merged = format!("not sent: {} merged already at {commit}", pr(13));
    assert_eq!(desk.lines(line_for(&pr(13))), Err(format!("{merged}.")));

    let other = MergeAsk {
        sha: "3".repeat(40),
        ..line_for(&pr(13))
    };
    let head = "1".repeat(40);
    let refused = format!(
        "{merged} from head {head}, not {} as your merge line names: check what merged.",
        other.sha
    );
    assert_eq!(desk.lines(other), Err(refused));

    for (number, how) in [(16, "is closed unmerged"), (17, "merged already")] {
        let refused = format!("not sent: {} {how}.", pr(number));
        assert_eq!(desk.lines(line_for(&pr(number))), Err(refused));
    }
    for member in [ME, LEAD] {
        let reached = desk
            .room
            .read(|mailroom| mailroom.traffic().reached(member));
        assert_eq!(reached.len(), 0, "{member} hears nothing");
    }
}

/// Break: refuse a line whose pull request did not read, and nobody asks for a merge while GitHub is away.
#[test]
fn a_merge_line_goes_out_where_its_pull_request_does_not_read() {
    let desk = Desk::new();
    let line = desk.merge_line("https://github.com/ada/company/pull/14");
    assert!(!desk.room.read(|mailroom| mailroom.answered(line.id)));
}

/// What a merge line for `pr` asks.
fn line_for(pr: &str) -> MergeAsk {
    MergeAsk {
        pr: pr.parse().expect("a pull request"),
        sha: "1".repeat(40),
        tested_on: "2".repeat(40),
        unnamed: None,
        by_itself: None,
    }
}

/// The caller's answer to `item` of the lead's; with `both`, as a notice that asks one back.
fn to_lead(item: MessageId, both: bool) -> Resolve {
    Resolve::Re {
        item,
        to: "lead-1".to_owned(),
        text: "main".to_owned(),
        notice: both,
        ask: both.then_some(AnsweredBy::Words),
        files: Vec::new(),
        about: None,
    }
}

/// `by`'s hold for `reason`, as `pr.holds` names it.
fn held(by: &str, reason: &str) -> (String, String) {
    (by.to_owned(), reason.to_owned())
}

/// Break: let any member end every hold, and a colleague lifts the stop of a finding they never saw; keep the last hold
/// alone, and the second member's word drops the first one's.
#[test]
fn a_pull_request_is_held_until_each_who_holds_it_or_the_manager_lets_it_go() {
    let desk = Desk::new();
    desk.hold(ME, "it loses a verdict").expect("a hold");
    desk.hold(OTHER, "it reads the wrong file")
        .expect("a second member's");
    desk.hold(ME, "it loses two verdicts")
        .expect("the first one's again");
    let both = [
        held("other", "it reads the wrong file"),
        held("me", "it loses two verdicts"),
    ];
    assert_eq!(desk.holds(), both);

    let refused = desk.unhold(LEAD).expect_err("the lead holds nothing");
    assert!(
        refused.contains("other holds") && refused.contains("it loses two verdicts"),
        "{refused}"
    );
    assert_eq!(desk.holds(), both);

    assert_eq!(desk.unhold(ME), Ok(vec!["me".to_owned()]));
    assert_eq!(desk.holds(), [held("other", "it reads the wrong file")]);
    assert_eq!(desk.unhold(BOSS), Ok(vec!["other".to_owned()]));
    assert_eq!(desk.holds(), []);
    let refused = desk.unhold(BOSS).expect_err("nothing is held");
    assert!(refused.contains("nobody holds"), "{refused}");
}

/// The holder ends it by the finder's message alone, and the finder without one. Breaks: end it by the holder's own word;
/// by a third member's message; by one that the finder wrote before, to somebody else or about something else; by an answer
/// to a question about something else; let a new hold of the holder's own take its place; drop the finder as the log is
/// opened.
#[test]
fn a_hold_for_a_finding_ends_by_the_word_of_who_found_it() {
    let desk = Desk::new();
    let own = "it loses a verdict";
    let theirs = |desk: &Desk| {
        desk.hold_for(
            ME,
            "it reads the wrong file",
            Some(Finding::Of("other".to_owned())),
        )
        .expect("a hold")
    };
    let lets = format!("let {PR} go");
    let answers = |question: &str| {
        let asked = desk.send(ME, "other", question);
        desk.resolved(OTHER, re(asked, "me")).id
    };
    let before = desk.send(OTHER, "me", &lets);
    desk.wind(SignedDuration::from_mins(1));
    theirs(&desk);
    desk.wind(SignedDuration::from_mins(1));
    let third = desk.send(LEAD, "me", &lets);
    let elsewhere = desk.send(OTHER, "lead-1", &lets);
    let another = desk.send(OTHER, "me", &format!("let {PR}3 go"));
    let aside = desk.send(OTHER, "me", "the build passed");
    let answered_aside = answers("which base?");
    desk.hold(ME, own).expect("one of its own beside it");
    assert_eq!(desk.unhold(ME), Ok(vec!["me".to_owned()]), "its own alone");

    for yes in [None]
        .into_iter()
        .chain([before, third, elsewhere, another, aside, answered_aside].map(Some))
    {
        let refused = desk
            .unhold_by(ME, yes)
            .expect_err("no word of who found it");
        assert!(
            refused.contains("whose word ends it") && refused.contains("--yes"),
            "{refused}"
        );
    }
    desk.unhold(LEAD).expect_err("a third member");
    let folder = desk.folder.path().join("messages");
    let pr: PullRequestRef = PR.parse().expect("a pull request");
    let again = Mailroom::open(&folder).expect("a reopen");
    let finders: Vec<_> = again
        .pr_holds(&pr)
        .iter()
        .map(|hold| hold.finder.as_deref())
        .collect();
    assert_eq!(finders, [Some(OTHER)]);

    assert_eq!(
        desk.unhold_by(ME, Some(answers(&format!("may {PR} go?")))),
        Ok(vec!["me".to_owned()])
    );
    theirs(&desk);
    assert_eq!(
        desk.unhold_by(ME, Some(desk.send(OTHER, "me", &format!("{PR} may go")))),
        Ok(vec!["me".to_owned()])
    );
    theirs(&desk);
    assert_eq!(desk.unhold(OTHER), Ok(vec!["me".to_owned()]));
    theirs(&desk);
    assert_eq!(desk.unhold(BOSS), Ok(vec!["me".to_owned()]));
    assert_eq!(desk.holds(), []);
}

/// Breaks: take a role for a member, and any of several lets it go; take the address alone, and a finding that a message
/// tells has nobody; forget that a finding is the caller's own; or ask the caller for a message of its own to end that hold.
#[test]
fn a_hold_names_one_member_whose_finding_it_is() {
    let desk = Desk::new();
    let told = desk.send(OTHER, "me", "it reads the wrong file");
    let finder = |finding: Finding| {
        desk.hold_for(ME, "see the finding", Some(finding))?;
        let prs = vec![PR.parse().expect("a pull request")];
        let holds = Desk::ask::<HoldsRoute, _>(desk.sending.clone(), ME, &prs)?;
        desk.unhold(BOSS)?;
        Ok::<_, String>(holds.into_iter().next().and_then(|hold| hold.finder))
    };
    assert_eq!(finder(Finding::In(told)), Ok(Some("other".to_owned())));
    for own in [Finding::Own, Finding::Of("me".to_owned())] {
        assert_eq!(finder(own), Ok(Some("me".to_owned())));
    }
    desk.hold_for(ME, "it loses a verdict", Some(Finding::Own))
        .expect("a hold");
    assert_eq!(desk.unhold(ME), Ok(vec!["me".to_owned()]));
    for nobody in [
        Finding::Of("developer".to_owned()),
        Finding::Of("nobody".to_owned()),
        Finding::In(told.next()),
    ] {
        finder(nobody).expect_err("no one member's finding");
    }
    let (message, member) = ("M-0012".parse(), "other".parse());
    assert_eq!(message, Ok(Finding::In("M-0012".parse().expect("an id"))));
    assert_eq!(member, Ok(Finding::Of("other".to_owned())));
}

/// Break: fold no hold as the log is opened, and a daemon's restart lets every pull request go.
#[test]
fn a_hold_outlasts_a_restart() {
    let desk = Desk::new();
    desk.hold(ME, "it loses a verdict").expect("a hold");
    let pr: PullRequestRef = PR.parse().expect("a pull request");
    let again = Mailroom::open(&desk.folder.path().join("messages")).expect("a reopen");
    let reasons: Vec<&str> = again
        .pr_holds(&pr)
        .iter()
        .map(|hold| hold.reason.as_str())
        .collect();
    assert_eq!(reasons, ["it loses a verdict"]);
}

/// Break: take a hold without its reason, and whoever is refused the merge learns nothing; drop one of the other checks,
/// and its text goes into the log for good.
#[test]
fn a_hold_says_why_in_one_short_line_without_a_credential() {
    let mut desk = Desk::new();
    desk.sending.secrets = Arc::new(Password);
    let long = "a".repeat(LONGEST_TEXT + 1);
    for (reason, why) in [
        (" ", "says why"),
        ("it loses rows\nsee the log", "one line"),
        (long.as_str(), "characters"),
        ("the login hunter2 is in it", "a credential (a password)"),
    ] {
        let refused = desk
            .hold(ME, reason)
            .expect_err("a reason the log must not keep");
        assert!(refused.contains(why), "{refused}");
    }
    assert_eq!(desk.holds(), []);
    desk.hold(ME, &long[1..]).expect("the longest reason");
}

/// Break: read the staff once in `re` or `hand` and again inside `send`.
#[test]
fn re_and_hand_read_the_staff_once() {
    struct Counted {
        reach: Reach,
        calls: Arc<AtomicUsize>,
    }
    impl Staff for Counted {
        fn reach(&self) -> Result<Reach, Refusal> {
            self.calls.fetch_add(1, Ordering::Relaxed);
            Ok(self.reach.clone())
        }
    }
    let mut desk = Desk::new();
    let calls = Arc::new(AtomicUsize::new(0));
    desk.sending.staff = Arc::new(Counted {
        reach: Reach {
            directory: Arc::new(directory()),
        },
        calls: Arc::clone(&calls),
    });

    let ask = desk.send(BOSS, "me", "check the build");
    calls.store(0, Ordering::Relaxed);
    let reply = Resolve::Re {
        item: ask,
        to: "boss".to_owned(),
        text: "passed".to_owned(),
        notice: false,
        ask: None,
        files: Vec::new(),
        about: None,
    };
    desk.resolved(ME, reply);
    assert_eq!(calls.load(Ordering::Relaxed), 1, "re reads staff once");

    let ask = desk.send(BOSS, "me", "check the tests");
    calls.store(0, Ordering::Relaxed);
    let hand = Resolve::Hand {
        item: ask,
        to: member_name("other"),
        text: "your area".to_owned(),
    };
    desk.resolved(ME, hand);
    assert_eq!(calls.load(Ordering::Relaxed), 1, "hand reads staff once");
}
