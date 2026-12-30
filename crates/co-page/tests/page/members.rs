//! `page.members`: what it says of each member, and what it keeps off the page.

use std::{
    collections::BTreeMap,
    fs,
    sync::Arc,
};

use co_core::{
    PrRow,
    Presence,
    Refusal,
    StaffList,
    StaffRoute,
    StaffRow,
    daemon::{
        Route,
        Serves,
    },
};
use co_fixtures::{
    movers::none_carried,
    tasks::{
        Stopped,
        linked,
        pull,
    },
};
use co_messages::traffic::{
    Moves,
    OpenAsk,
    TrafficRoute,
};
use co_page::{
    members::{
        AtLimit,
        Crew,
        Crews,
        Member,
    },
    runs::{
        QueuedRun,
        RunsRoute,
        TestRuns,
        TestedRequest,
    },
};
use co_shown::Line;
use co_store::action::{
    Action,
    ChatsRoute,
    InChat,
};

use crate::day::{
    HIDDEN,
    OPEN,
    Page,
    at,
    created,
};

/// A staff list that stands.
#[derive(Clone, Default)]
pub(crate) struct Staff(pub(crate) Vec<StaffRow>);

impl Serves for Staff {
    type Route = StaffRoute;
    type Error = Refusal;

    fn serve(&self, (): ()) -> Result<StaffList, Refusal> {
        Ok(StaffList {
            v: StaffList::VERSION,
            staff: self.0.clone(),
        })
    }
}

/// An answer of the route `R` that stands.
pub(crate) struct Told<R: Route>(pub(crate) R::Answer);

impl<R> Serves for Told<R>
where
    R: Route<Answer: Clone + Send + Sync> + Send + Sync,
{
    type Route = R;
    type Error = Refusal;

    fn serve(&self, _: R::Ask) -> Result<R::Answer, Refusal> {
        Ok(self.0.clone())
    }
}

/// The members whose plan's limit ended their last turn, by name.
#[derive(Default)]
pub(crate) struct Ended(pub(crate) Vec<&'static str>);

impl AtLimit for Ended {
    fn limited(&self, member: &StaffRow) -> bool {
        self.0.contains(&member.name.as_str())
    }
}

/// What no log of the company says.
#[derive(Default)]
pub(crate) struct Now {
    pub(crate) staff: Vec<StaffRow>,
    pub(crate) limits: Ended,
    pub(crate) runs: Vec<QueuedRun>,
    pub(crate) checks: Vec<TestedRequest>,
    pub(crate) asks: Vec<OpenAsk>,
    /// What each chat holds, by the session of its member.
    pub(crate) chats: BTreeMap<String, InChat>,
}

impl Page {
    /// The route over this company as `now` has it.
    pub(crate) fn crews(
        &self,
        now: Now,
    ) -> Crews<Staff, Told<RunsRoute>, Told<TrafficRoute>> {
        Crews {
            staff: Staff(now.staff),
            chats: Box::new(Told::<ChatsRoute>(now.chats)),
            screens: Arc::clone(&self.days.screens),
            limits: Arc::new(now.limits),
            kept: Arc::clone(&self.days.staff),
            store: Arc::clone(self.store().reading()),
            questions: self.questions.clone(),
            movers: self.movers.clone(),
            carried: none_carried(),
            runs: Arc::new(Told(TestRuns {
                since: at(0),
                requests: now.checks,
                here: Some(now.runs),
            })),
            messages: Arc::new(Told(Moves {
                asks: now.asks,
                messages: Vec::new(),
                more: false,
            })),
            clock: Arc::new(Stopped),
        }
    }

    /// What the route answers for `staff` alone.
    fn crew(&self, staff: Vec<StaffRow>) -> Result<Crew, Refusal> {
        self.crews(Now {
            staff,
            ..Now::default()
        })
        .serve(())
    }
}

pub(crate) fn row(name: &str, role: &str) -> StaffRow {
    StaffRow {
        session: "local_0c1d".into(),
        name: name.into(),
        role: role.into(),
        hired: "2026-12-01T09:00:00+00:00".into(),
        state: Presence::Down,
        since: None,
        unread: 3,
        woke: None,
        limits: vec!["takes no reviews (until T-0008 is done)".into()],
        older_settings: false,
    }
}

/// A member goes out with its name, role, state and the moment that began, and with nothing else of the staff list.
/// Break: answer the staff list itself, and the session id, the unread count and the limits go out.
#[test]
fn a_member_shows_its_name_role_and_state_since_when_and_no_more() {
    let working = StaffRow {
        state: Presence::Working,
        since: Some("2026-12-18T09:30:00+00:00".parse().expect("a moment")),
        ..row("dev-1", "developer")
    };
    let crew = Page::open()
        .crew(vec![working, row("lead-1", "team-lead")])
        .expect("an answer");

    assert_eq!(
        serde_json::to_string(&crew).expect("a text"),
        concat!(
            r#"{"members":[{"name":"dev-1","role":"developer","state":"working","since":"2026-12-18T09:30:00+00:00","stands":null,"holds":null},"#,
            r#"{"name":"lead-1","role":"team-lead","state":"down","since":null,"stands":{"is":"unable","why":"down"},"holds":null}]}"#
        )
    );
}

/// A member whose role names what the page never shows is left out whole. A role's markup stays as text, and a mark
/// that turns text around goes. Break: judge the role alone, and the member goes out without one.
#[test]
fn a_member_that_names_a_listed_task_is_left_out() {
    let staff = vec![
        row("dev-1", "developer of T-0008"),
        row("dev-2", "developer of T\u{200b}-0008"),
        row("dev-3", "<b>developer\u{202e}</b>"),
    ];

    let Crew { members } = Page::open().crew(staff).expect("an answer");

    let shown: Vec<(&str, Option<&str>)> = members
        .iter()
        .map(|Member { name, role, .. }| (name.as_str(), role.as_ref().map(Line::as_str)))
        .collect();
    assert_eq!(shown, [("dev-3", Some("<b>developer</b>"))]);
}

/// Without the list the route refuses. Break: answer before the judge is asked for.
#[test]
fn no_list_no_members() {
    let page = Page::open();
    fs::remove_file(page.home.path().join("build/page.toml")).expect("the list goes");

    assert!(page.crew(vec![row("dev-1", "developer")]).is_err());
}

/// Each member shows the action of its chat, in a few words, and what that waits for. One on a task or in a repository that
/// the page never shows is told as none, and so is one that no task holds. Breaks: judge the row's name without its task;
/// or answer the action's key.
#[test]
fn a_member_shows_what_its_chat_holds() {
    let page = Page::open();
    let shown = |(action, task): (&str, &str), waits: Option<&str>| {
        let chat = InChat {
            action: action.parse().expect("an action"),
            task: Some(task.parse().expect("a task")),
            waits: waits.map(str::to_owned),
        };
        let now = Now {
            staff: vec![row("dev-1", "developer")],
            chats: BTreeMap::from([("local_0c1d".to_owned(), chat)]),
            ..Now::default()
        };
        let crew = page.crews(now).serve(()).expect("an answer");
        crew.members.into_iter().next().expect("dev-1").holds
    };
    let told = |action: &str, task: &str, waits| {
        let held = shown((action, task), waits)?;
        let text = |line: Line| line.as_str().to_owned();
        Some((
            text(held.action),
            held.task.to_string(),
            held.row.map(text),
            held.waits.map(text),
        ))
    };
    let own = |text: &str| Some(text.to_owned());
    assert_eq!(
        told("developer/work/T-0001/Cart", "T-0001", Some("its review")),
        Some((
            "Cart".into(),
            "T-0001".into(),
            own("Cart"),
            own("its review")
        ))
    );
    page.log("T-0001", 1, "local_dev", linked(OPEN));
    let review = Action::review("developer", pull(OPEN).into());
    assert_eq!(
        told(&review.to_string(), "T-0001", None),
        Some((review.act.short(), "T-0001".into(), None, None))
    );
    let secret = Action::review("developer", pull(HIDDEN).into()).to_string();
    for (hidden, task) in [
        ("developer/work/T-0008/Cart", "T-0008"),
        (secret.as_str(), "T-0001"),
        ("developer/work/T-0404/Cart", "T-0404"),
    ] {
        assert_eq!(told(hidden, task, None), None, "{hidden}");
    }
}

/// T-0004's row `Prices` is what the page never shows; T-0004 itself and its row `Cart` are shown. Breaks: judge what a row waits
/// for without its task; or a review without the rows of its request.
#[test]
fn a_hidden_row_is_named_by_no_wait_and_no_review() {
    let page = Page::open();
    page.log("T-0004", 0, "local_manager", created());
    page.log("T-0004", 1, "local_dev", linked(OPEN));
    page.log(
        "T-0004",
        2,
        "local_dev",
        PrRow {
            url: pull(OPEN).into(),
            row: "Prices".to_owned(),
            beside: Vec::new(),
        }
        .into(),
    );
    let shown = |action: &str, waits: Option<&str>| {
        let chat = InChat {
            action: action.parse().expect("an action"),
            task: Some("T-0004".parse().expect("a task")),
            waits: waits.map(str::to_owned),
        };
        let now = Now {
            staff: vec![row("dev-1", "developer")],
            chats: BTreeMap::from([("local_0c1d".to_owned(), chat)]),
            ..Now::default()
        };
        let crew = page.crews(now).serve(()).expect("an answer");
        let holds = &crew.members[0].holds;
        serde_json::to_string(holds).expect("a text")
    };
    let own = shown("developer/work/T-0004/Prices", None);
    let wait = shown("developer/work/T-0004/Cart", Some("`Prices`"));
    let review = shown(
        &Action::review("developer", pull(OPEN).into()).to_string(),
        None,
    );
    assert_eq!(own, "null", "the row itself");
    assert!(
        !wait.contains("Prices") && review == "null",
        "wait: {wait}\nreview: {review}"
    );
}
