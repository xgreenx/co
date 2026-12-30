//! `page.table`: all unfinished work, each task and row where it stands.

use std::{
    collections::BTreeMap,
    sync::Arc,
};

use co_core::{
    Decision,
    PrState,
    PullRequestRef,
    Refusal,
    RowCancelled,
    TimePart,
    Verdict,
    daemon::Serves,
};
use co_fixtures::{
    orders::Orders as _,
    tasks::linked,
};
use co_ledger::{
    reviews::{
        NeededReview,
        ReviewStands,
        TellsReviews,
    },
    stages::{
        Ask,
        LateAnswer,
        Stages,
        StagesRoute,
        Standing,
        StepsDone,
    },
};
use co_messages::{
    msg::press::routes::KeepsSeen as _,
    word::Word,
};
use co_page::table::{
    Answered,
    Awaited,
    Awaits,
    LateLine,
    Named,
    Plain,
    RequestState,
    Review,
    Stands,
    Sum,
    Table,
    TableRoute,
    TableRow,
    WorkTable,
};
use co_shown::Line;
use co_store::{
    OwnerWords,
    Points,
    Stage,
};

use crate::{
    day::{
        HIDDEN,
        at,
        created,
        settled,
        verdict,
    },
    mail::Desk,
    talk::{
        question,
        task,
    },
};

/// Before anything was said.
const BEGAN: &str = "2026-01-01T00:00:00Z";
const PR: &str = "https://github.com/acme/shop/pull/";

/// The reviews that the daemon tells of.
#[derive(Clone, Default)]
struct Called(BTreeMap<PullRequestRef, Vec<NeededReview>>);

impl TellsReviews for Called {
    fn reviews(&self) -> BTreeMap<PullRequestRef, Vec<NeededReview>> {
        self.0.clone()
    }
}

/// What the daemon tells of the stages.
struct Told(Result<Stages, &'static str>);

impl Serves for Told {
    type Route = StagesRoute;
    type Error = Refusal;

    fn serve(&self, _: Ask) -> Result<Stages, Refusal> {
        self.0.clone().map_err(Refusal::new)
    }
}

impl Desk {
    fn table(&self, stages: Result<Stages, &'static str>) -> Table {
        self.work_table(stages).serve(()).expect("a table")
    }

    /// The reviews of `pr`, the one request of the one row, as `called` tells of them.
    fn reviews(&self, pr: &str, called: Called) -> Option<Vec<Review>> {
        let till = standing(Stage::InReview, "waits for its reviewers", &[pr]);
        let stages = Stages {
            rows: [("T-0001/Till".parse().expect("a key"), till)].into(),
            before: [].into(),
            failed: None,
            at: Some(at(90)),
        };
        let table = self.called_table(Ok(stages), called).serve(());
        let table = table.expect("a table");
        table.epics[0].rows[0].facts.requests[0].reviews.clone()
    }

    /// The route over this company, whose rows stand at `stages`.
    pub(crate) fn work_table(
        &self,
        stages: Result<Stages, &'static str>,
    ) -> impl Serves<Route = TableRoute, Error = Refusal> + use<> {
        self.called_table(stages, Called::default())
    }

    /// The same while the reviews stand as `called` tells.
    fn called_table(
        &self,
        stages: Result<Stages, &'static str>,
        called: Called,
    ) -> impl Serves<Route = TableRoute, Error = Refusal> + use<> {
        WorkTable {
            talk: Arc::new(self.said.route()),
            seen: Arc::clone(&self.seen),
            stages: Arc::new(Told(stages)),
            reviews: Arc::new(called),
        }
    }
}

/// A plan of `rows`, each `task | owner | after | points | what | why | gives | state`.
pub(crate) fn plan(rows: &[&str]) -> String {
    let head = "| task | owner | after | points | what | why | gives | state |\n|---|---|---|---|---|---|---|---|\n";
    let rows: String = rows.iter().map(|row| format!("| {row} |\n")).collect();
    format!("# Plan\n\n{head}{rows}")
}

pub(crate) fn standing(stage: Stage, next: &str, requests: &[&str]) -> Standing {
    let requests = requests.iter().map(|pr| pr.parse().expect("a request"));
    Standing {
        writes: None,
        stage,
        steps: Some(StepsDone { done: 1, all: 3 }),
        time: None,
        next: next.to_owned(),
        helps: Vec::new(),
        for_owner: None,
        late: None,
        merged: 0,
        requests: requests.collect(),
        drafts: Vec::new(),
        moved: Some(at(60)),
        waits_since: None,
    }
}

fn text(line: &str) -> Line {
    serde_json::from_value(line.into()).expect("a line")
}

/// Breaks: list the rows as the plan has them; count a finished row, or one without points as none; call each open request
/// ready; leave out the plain words; or show a row or a request that names what is listed.
#[test]
fn the_table_has_each_row_in_its_place_with_its_stage_and_its_plain_words() {
    let desk = Desk::open(BEGAN);
    let page = &desk.said.page;
    page.hire("local_dev", "dev-1");
    page.log("T-0002", 0, "local_manager", created());
    let rows = [
        "Menu **What we sell** | free (developer) | Till | | | | | open",
        "Till | dev-1 | any | 5 | You pay by card. | Coins ran out. | Shorter queues. | open",
        "Lamp of T-0008 | dev-1 | any | 8 | A lamp. | | | open",
        "Attic | dev-1 | any | 3 | | | | done",
    ];
    page.write("T-0001", "plan.md", &plan(&rows));
    let store = page.store();
    store.order_tasks(&["T-0002", "T-0001"]);
    store.order_rows("T-0001", &["Till", "Menu"]);
    store.put_first("T-0001", "Menu");
    page.log(
        "T-0001",
        5,
        "local_dev",
        settled(&format!("{PR}3"), PrState::Merged),
    );
    let [draft, open, merged] = [7, 8, 3].map(|n| format!("{PR}{n}"));
    let mut till = standing(
        Stage::InReview,
        "approves by architect",
        &[&draft, &open, HIDDEN, &merged],
    );
    till.drafts = vec![draft.parse().expect("a request")];
    let stages = Stages {
        rows: [("T-0001/Till".parse().expect("a key"), till)].into(),
        failed: Some("acme/shop#9 is not read yet".to_owned()),
        before: [].into(),
        at: Some(at(90)),
    };

    let table = desk.table(Ok(stages));

    let epics: Vec<_> = table
        .epics
        .iter()
        .map(|epic| (epic.facts.id.as_str(), epic.place, epic.rows.len()))
        .collect();
    assert_eq!(epics, [("T-0002", Some(1), 0), ("T-0001", Some(2), 2)]);
    let sum = Sum {
        rows: 2,
        points: 5,
        without_points: 1,
        stages: [(Stage::InReview, 1)].into(),
    };
    assert_eq!((&table.sum, &table.epics[1].sum), (&sum, &sum));
    assert_eq!(table.hidden, 1);
    assert_eq!(table.stages_at, Some(at(90)));
    assert_eq!(
        table.stages_missing,
        Some(text("acme/shop#9 is not read yet"))
    );

    let [till, menu] = &table.epics[1].rows[..] else {
        panic!("two rows: {:?}", table.epics[1].rows)
    };
    assert_eq!(
        (
            till.facts.key.to_string().as_str(),
            till.place,
            till.global,
            till.facts.set
        ),
        ("T-0001/Till", Some(1), Some(2), false)
    );
    assert_eq!(
        (
            menu.facts.key.to_string().as_str(),
            menu.place,
            menu.global,
            menu.facts.set
        ),
        ("T-0001/Menu", Some(2), Some(1), true)
    );
    assert_eq!(till.facts.points.map(u8::from), Some(5));
    assert_eq!(menu.facts.points, None::<Points>);
    assert_eq!(menu.facts.label, Some(text("What we sell")));
    assert_eq!(
        (&menu.facts.after[..], &menu.facts.free_for),
        (&[text("Till")][..], &Some(text("developer")))
    );
    assert_eq!(
        (menu.facts.stage, &menu.facts.next, &menu.facts.plain),
        (None, &None, &None)
    );
    assert_eq!(
        (till.facts.stage, &till.facts.next),
        (Some(Stage::InReview), &Some(text("approves by architect")))
    );
    assert_eq!(till.facts.moved, Some(at(60)));
    let requests: Vec<_> = till
        .facts
        .requests
        .iter()
        .map(|one| (one.link.number, one.state))
        .collect();
    assert_eq!(
        requests,
        [
            (7, RequestState::Draft),
            (8, RequestState::Open),
            (3, RequestState::Merged)
        ]
    );
    let plain = Plain {
        what: text("You pay by card."),
        why: Some(text("Coins ran out.")),
        gives: Some(text("Shorter queues.")),
    };
    assert_eq!(till.facts.plain, Some(plain));
}

/// What a row waits for stands behind the words as things of a kind, each by its plain words, and what names something
/// listed is left out. Breaks, in `Open::awaits()`: name a row as the plan does; show the hidden row;
/// call a row that no plan has one that comes. Or keep the names in the words, in `Open::row()`.
#[test]
fn a_waiting_row_lists_what_it_waits_for() {
    let desk = Desk::open(BEGAN);
    let page = &desk.said.page;
    page.log("T-0002", 0, "local_manager", created());
    let after = format!(
        "Till, Shelf, Lamp, T-0002 Oven, Gone, Q-0001, {PR}7, release:acme/shop@v2, run 128"
    );
    let rows = [
        format!("Menu | free (developer) | {after} | | | | | open"),
        "Till | dev-1 | any | 5 | You pay by card. | | | open".to_owned(),
        "Shelf **Where it stands** | dev-1 | any | 5 | | | | open".to_owned(),
        "Lamp of T-0008 | dev-1 | any | 8 | A lamp. | | | open".to_owned(),
    ];
    page.write(
        "T-0001",
        "plan.md",
        &plan(&rows.each_ref().map(String::as_str)),
    );
    page.write(
        "T-0002",
        "plan.md",
        &plan(&["Oven | dev-1 | any | 1 | It bakes. | | | open"]),
    );
    desk.said.asks(question());
    let waiting = Standing {
        for_owner: Some(OwnerWords {
            says: "waits for".to_owned(),
            lists: true,
        }),
        ..standing(Stage::Waiting, "waits for `Till`", &[])
    };
    let stages = Stages {
        rows: [
            ("T-0001/Menu".parse().expect("a key"), waiting),
            (
                "T-0001/Till".parse().expect("a key"),
                standing(Stage::Working, "is being written", &[]),
            ),
        ]
        .into(),
        failed: None,
        before: [].into(),
        at: Some(at(90)),
    };

    let table = desk.table(Ok(stages));

    let rows = || table.epics.iter().flat_map(|epic| &epic.rows);
    let row = |key: &str| {
        rows()
            .find(|row| row.facts.key.to_string() == key)
            .expect("the row")
    };
    assert_eq!(
        (
            &row("T-0001/Till").facts.next,
            &row("T-0001/Till").facts.waits
        ),
        (&Some(text("is being written")), &None)
    );
    let menu = row("T-0001/Menu");
    assert_eq!(menu.facts.next, Some(text("waits for")));
    let piece = |key: &str, name: Option<&str>| Awaits::Piece {
        key: key.parse().expect("a key"),
        name: name.map(text),
    };
    let request = format!("{PR}7")
        .parse::<PullRequestRef>()
        .expect("a request");
    let waits = [
        (piece("T-0001/Till", Some("You pay by card.")), false),
        (piece("T-0001/Shelf", Some("Where it stands")), false),
        (piece("T-0002/Oven", Some("It bakes.")), false),
        (piece("T-0001/Gone", None), true),
        (
            Awaits::Question {
                id: "Q-0001".parse().expect("a question"),
                what: Some(text("Which colour?")),
                to: Some(text("owner")),
            },
            false,
        ),
        (Awaits::Request(request.into()), true),
        (
            Awaits::Release {
                repo: text("acme/shop"),
                tag: Some(text("v2")),
            },
            false,
        ),
        (Awaits::Run { id: 128 }, false),
    ];
    let waits = waits.map(|(what, never)| Awaited { what, never });
    assert_eq!(menu.facts.waits.as_deref(), Some(&waits[..]));
    let wire = serde_json::to_string(menu).expect("it is written");
    assert_eq!(
        serde_json::from_str::<TableRow>(&wire).expect("it is read"),
        *menu
    );
}

/// Right after a start of the daemon. Breaks: leave the stage out; show it as if it was told now.
#[test]
fn a_row_shows_the_stage_it_was_last_known_at() {
    let desk = Desk::open(BEGAN);
    let page = &desk.said.page;
    page.write(
        "T-0001",
        "plan.md",
        &plan(&["Till | dev-1 | any | 5 | | | | open"]),
    );
    let till = standing(Stage::InReview, "approves by architect", &[]);
    let stages = Stages {
        rows: [].into(),
        before: [("T-0001/Till".parse().expect("a key"), till)].into(),
        failed: Some("GitHub is still being read".to_owned()),
        at: None,
    };

    let table = desk.table(Ok(stages));

    let row = &table.epics[0].rows[0].facts;
    assert_eq!((row.stage, row.last_known), (Some(Stage::InReview), true));
    assert_eq!(row.next, Some(text("approves by architect")));
    assert_eq!(table.sum.stages, [(Stage::InReview, 1)].into());
    assert_eq!(table.stages_at, None);
}

/// A row's answer to why its time ran out stands as a line the page may show. Breaks: hand the answer on as written, so
/// one that names what the page never shows stands in the table.
#[test]
fn a_row_shows_its_late_answer_unless_it_names_what_the_page_never_shows() {
    let late = |text: &str| -> Option<LateLine> {
        let desk = Desk::open(BEGAN);
        let page = &desk.said.page;
        page.write(
            "T-0001",
            "plan.md",
            &plan(&[
                "Till | dev-1 | any | 5 | | | | open",
                "Lamp of T-0008 | dev-1 | any | 8 | | | | open",
            ]),
        );
        let mut till = standing(Stage::Working, "is being written", &[]);
        till.late = Some(LateAnswer {
            part: TimePart::Reviews,
            text: text.to_owned(),
            at: at(80),
        });
        let stages = Stages {
            rows: [("T-0001/Till".parse().expect("a key"), till)].into(),
            before: [].into(),
            failed: None,
            at: Some(at(90)),
        };
        let table = desk.table(Ok(stages));
        assert_eq!(table.hidden, 1);
        table.epics[0].rows[0].facts.late.clone()
    };

    let shown = LateLine {
        part: TimePart::Reviews,
        text: text("two rounds of review"),
        at: at(80),
    };
    assert_eq!(late("two rounds of review"), Some(shown));
    assert_eq!(late("waited on T-0008"), None);
}

/// Break: refuse the table where the stages are refused.
#[test]
fn the_table_stands_while_nobody_tells_the_stages() {
    let desk = Desk::open(BEGAN);
    let page = &desk.said.page;
    page.write(
        "T-0001",
        "plan.md",
        &plan(&["Till | dev-1 | any | 5 | | | | open"]),
    );

    let table = desk.table(Err("GitHub is still being read"));

    assert_eq!(
        (table.sum.rows, table.epics[0].rows[0].facts.stage),
        (1, None)
    );
    assert_eq!(table.stages_at, None);
    assert_eq!(
        table.stages_missing,
        Some(text("GitHub is still being read"))
    );
}

/// Breaks: count what was said at another row or at none; count the answers as comments; count an answer that was read at
/// its row; or count a comment that names what is listed.
#[test]
fn a_row_counts_its_comments_and_the_answers_that_are_unread() {
    let desk = Desk::open(BEGAN);
    let rows = [
        "Oven | dev-1 | any | 5 | | | | open",
        "Door | dev-1 | any | 3 | | | | open",
    ];
    desk.said.page.write("T-0001", "plan.md", &plan(&rows));
    let said = || {
        let table = desk.table(Err("GitHub is still being read"));
        let rows = table.epics[0].rows.iter();
        rows.map(|row| (row.facts.said.comments, row.facts.said.unseen))
            .collect::<Vec<_>>()
    };
    assert_eq!(said(), [(0, 0), (0, 0)]);
    desk.answered_at(None, 1, "It is.");
    desk.answered_at(Some("Oven"), 2, "It is off.");
    let read = desk.newest().place.to_string();
    desk.answered_at(Some("Oven"), 3, "Still.");
    let hidden = Word::About {
        task: task("T-0001"),
        row: Some("Door".parse().expect("a row")),
        text: format!("Is it as in {HIDDEN}?"),
    };
    desk.said.say(4, hidden);
    assert_eq!(said(), [(2, 2), (0, 0)]);

    let oven = "Oven".parse().expect("a row");
    desk.seen
        .seen(&task("T-0001"), Some(&oven), &read)
        .expect("a mark");
    assert_eq!(said(), [(2, 1), (0, 0)]);
}

/// Breaks: count a cancelled row in the sum; show one that somebody else dropped, or that is open again in the plan; or
/// show one that was taken back.
#[test]
fn a_cancelled_row_stands_beside_the_others_until_it_is_taken_back() {
    let desk = Desk::open(BEGAN);
    let page = &desk.said.page;
    let rows = [
        "Till | dev-1 | any | 5 | | | | open",
        "Menu **What we sell** | dev-1 | any | 3 | You see it. | | | dropped",
        "Lamp | dev-1 | any | 2 | | | | dropped",
    ];
    page.write("T-0001", "plan.md", &plan(&rows));
    let cancelled = |state: Option<&str>| RowCancelled {
        row: "Menu".into(),
        state: state.map(str::to_owned),
        word: "W-0007".parse().expect("a word"),
    };
    page.log("T-0001", 60, "owner", cancelled(Some("open")).into());
    let table = || {
        desk.table(Err("GitHub is still being read"))
            .epics
            .remove(0)
    };

    let epic = table();
    assert_eq!((epic.sum.rows, epic.sum.points), (1, 5));
    let [menu] = &epic.facts.cancelled[..] else {
        panic!("one row: {:?}", epic.facts.cancelled)
    };
    assert_eq!(menu.key.to_string(), "T-0001/Menu");
    assert_eq!(
        (&menu.label, menu.at),
        (&Some(text("What we sell")), at(60))
    );
    assert_eq!(menu.word.to_string(), "W-0007");

    let again = [
        rows[0],
        "Menu **What we sell** | dev-1 | any | 3 | You see it. | | | open",
        rows[2],
    ];
    page.write("T-0001", "plan.md", &plan(&again));
    assert_eq!(
        (table().facts.cancelled, table().sum.rows),
        (Vec::new(), 2),
        "somebody opened it again"
    );
    page.write("T-0001", "plan.md", &plan(&rows));
    assert_eq!(table().facts.cancelled.len(), 1);

    page.log("T-0001", 120, "owner", cancelled(None).into());
    assert_eq!(table().facts.cancelled, []);
}

/// Breaks: leave a review with its first reader; tell a verdict that the store has only once the reviewers' caller looked;
/// show the author's own, or the standing one as an earlier one; call a reader that the page can't name nobody; call a
/// review free that nobody told of; or leave the owner's approve out.
#[test]
fn a_request_shows_who_reads_it_and_what_was_answered_before() {
    let desk = Desk::open(BEGAN);
    let page = &desk.said.page;
    for (session, name) in [("local_dev", "dev-1"), ("local_two", "dev-2")] {
        page.hire(session, name);
    }
    page.write(
        "T-0001",
        "plan.md",
        &plan(&["Till | dev-1 | any | 5 | | | | open"]),
    );
    let pr = format!("{PR}8");
    page.log("T-0001", 5, "local_dev", linked(&pr));
    for (minute, session, decision) in [
        (6, "local_dev", Decision::Approve),
        (10, "local_two", Decision::Changes),
    ] {
        let given = Verdict {
            decision,
            ..verdict(&pr)
        };
        page.log("T-0001", minute, session, given.into());
    }
    assert_eq!(desk.reviews(&pr, Called::default()), None);
    let known = |name: &str| Named::Known(name.parse().expect("a name"));
    let asked = Answered {
        by: known("dev-2"),
        decision: Decision::Changes,
        at: at(10),
    };
    let read = |by: &str, since| ReviewStands::Read {
        by: by.to_owned(),
        since: at(since),
    };
    let given = ReviewStands::Given {
        by: "local_two".to_owned(),
        decision: Decision::Changes,
        at: at(10),
    };
    let now = |by| Stands::Read { by, since: at(20) };
    for (told, stands, before) in [
        (given, Stands::Given(asked.clone()), vec![]),
        (read("local_two", 9), Stands::Given(asked.clone()), vec![]),
        (
            read("local_two", 20),
            now(known("dev-2")),
            vec![asked.clone()],
        ),
        (
            read("local_dev", 20),
            now(known("dev-1")),
            vec![asked.clone()],
        ),
        (
            read("local_gone", 20),
            now(Named::Held),
            vec![asked.clone()],
        ),
        (
            ReviewStands::Free { since: at(20) },
            Stands::Free { since: at(20) },
            vec![asked.clone()],
        ),
        (ReviewStands::Stopped, Stands::Stopped, vec![asked.clone()]),
        (ReviewStands::NobodyCan, Stands::NobodyCan, vec![asked]),
    ] {
        let called = NeededReview {
            group: vec!["developer".to_owned()],
            stands: told.clone(),
        };
        let called = Called([(pr.parse().expect("a request"), vec![called])].into());
        let shown = Review {
            group: vec![text("developer")],
            stands,
            before,
        };
        assert_eq!(desk.reviews(&pr, called), Some(vec![shown]), "{told:?}");
    }

    let yes = Verdict {
        role: "owner".into(),
        ..verdict(&pr)
    };
    page.log("T-0001", 30, "owner", yes.into());
    let called = NeededReview {
        group: vec!["developer".to_owned()],
        stands: ReviewStands::NobodyCan,
    };
    let called = Called([(pr.parse().expect("a request"), vec![called])].into());
    let shown = desk.reviews(&pr, called).expect("a review");
    assert_eq!(
        shown[0].before.len(),
        2,
        "the owner's stands beside dev-2's"
    );
}
