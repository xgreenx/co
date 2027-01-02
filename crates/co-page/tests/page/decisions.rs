//! `page.decisions`: what it says of each decision, in which pieces, and what it keeps off the page.

use std::{
    fs,
    iter,
    sync::Arc,
};

use co_core::{
    Build,
    Config,
    DecisionId,
    Way,
    daemon::Serves as _,
};
use co_ledger::decisions::{
    Draft,
    Ends,
    Fits,
    KeptLedger,
    Ledger,
    Level,
    Line as DecisionLine,
    Reach,
    Spoken,
    WordGiven,
};
use co_page::decisions::{
    Ask,
    Decisions,
    DecisionsRoute,
    EveryDecision,
    OwnerSaid,
};
use co_shown::Line;
use co_store::{
    log::LogRow as _,
    store::{
        CURRENT,
        ReadStore,
        Store,
    },
};

use crate::day::{
    Page,
    at,
    created,
};

/// The owner's word on the cart, recorded in T-0001.
pub(crate) fn cart() -> Draft {
    Draft {
        said: "2026-12-17T09:30Z".parse().expect("a time"),
        words: "Yes, red.".into(),
        settles: "The cart is red.".into(),
        task: Some("T-0001".into()),
        source: "chat:1".parse().expect("a source"),
        supersedes: None,
        owes_word: false,
        reach: None,
        word: None,
        message: None,
        question: None,
        keeps: None,
        wanted: None,
    }
}

/// A word on P-0001 that says nothing yet.
pub(crate) fn no_word() -> WordGiven {
    WordGiven {
        order: "P-0001".parse().expect("a decision"),
        places: Vec::new(),
        otherwise: Vec::new(),
        again: Vec::new(),
        same: Vec::new(),
        met: Vec::new(),
        dropped: Vec::new(),
        rows: Vec::new(),
        by: "dry-lead".to_owned(),
        at: at(1),
    }
}

/// For the whole company, until another decision replaces it.
pub(crate) fn company() -> Reach {
    Reach::of(Level::Company, Ends::Replaced).expect("a reach")
}

impl Page {
    /// The decisions of this company, not read yet.
    pub(crate) fn ledger(&self) -> Arc<KeptLedger> {
        let store = ReadStore::folder(self.home.path().join("tasks"));
        Arc::new(KeptLedger::of(Arc::new(store)))
    }

    /// Writes `word` down in the log of the decisions.
    pub(crate) fn word(&self, word: WordGiven) {
        let folder = self.home.path().join("tasks").join(DecisionLine::FOLDER);
        let log = folder.join(CURRENT);
        let text = fs::read_to_string(&log).expect("the log");
        let line = word.line().line().expect("a line");
        fs::write(log, format!("{text}{line}\n")).expect("the log");
    }

    /// The log holds `fits` too.
    pub(crate) fn fits(&self, fits: &Fits) {
        let folder = self.home.path().join("tasks").join(DecisionLine::FOLDER);
        let log = folder.join(CURRENT);
        let text = fs::read_to_string(&log).expect("the log");
        let line = fits.line().line().expect("a line");
        fs::write(log, format!("{text}{line}\n")).expect("the log");
    }

    /// The company's settings ask for a word on the owner's orders from now on.
    pub(crate) fn asks_word(&self) {
        let routing = self.home.path().join("build/routing.toml");
        let text = fs::read_to_string(&routing).expect("the routing table");
        let on = text.replacen("asks_word = false", "asks_word = true", 1);
        assert_ne!(on, text);
        fs::write(routing, on).expect("the routing table");
    }

    fn every_decision(&self) -> EveryDecision {
        let build = self.home.path().join("build");
        fs::write(build.join("projects.toml"), "shop = [\"acme/shop\"]\n")
            .expect("the projects");
        EveryDecision {
            ledger: self.ledger(),
            staff: Arc::clone(&self.days.staff),
            screens: Arc::clone(&self.days.screens),
            build: Build::at(build),
        }
    }

    /// Records `drafts` in turn: their ids.
    pub(crate) fn says(
        &self,
        drafts: impl IntoIterator<Item = Draft>,
    ) -> Vec<DecisionId> {
        let folder = self.home.path().join("tasks").join(DecisionLine::FOLDER);
        fs::create_dir_all(&folder).expect("a folder");
        let log = folder.join(CURRENT);
        let approvals = Config::load(&Build::compiled())
            .expect("the settings")
            .approvals;
        let store = Store::folder(self.home.path().join("tasks"));
        let mut text = fs::read_to_string(&log).unwrap_or_default();
        let ids = drafts
            .into_iter()
            .map(|draft| {
                let checked = draft.checked(&approvals, &store).expect("a decision");
                let ledger: Ledger = text.parse().expect("the log");
                let (decision, line) = ledger.add(checked, at(0)).expect("a line");
                text = format!("{text}{}\n", line.line().expect("a line"));
                decision.id
            })
            .collect();
        fs::write(log, text).expect("the log");
        ids
    }

    /// `draft` recorded as [`Page::says`] and then `times` - 1 times more, each with the next id.
    fn says_often(&self, draft: Draft, times: usize) -> Vec<DecisionId> {
        let [first] = self.says([draft])[..] else {
            panic!("one decision")
        };
        let log = self
            .home
            .path()
            .join("tasks")
            .join(DecisionLine::FOLDER)
            .join(CURRENT);
        let text = fs::read_to_string(&log).expect("the log");
        let line = text.lines().last().expect("its line");
        let ids: Vec<DecisionId> = iter::successors(Some(first), |id| Some(id.next()))
            .take(times)
            .collect();
        let more = ids[1..]
            .iter()
            .map(|id| line.replace(&first.to_string(), &id.to_string()) + "\n");
        fs::write(&log, text.clone() + &more.collect::<String>()).expect("the log");
        ids
    }

    fn decisions(&self, ask: Ask) -> Decisions {
        self.every_decision().serve(ask).expect("an answer")
    }
}

fn ids(Decisions { decisions, .. }: &Decisions) -> Vec<DecisionId> {
    decisions.iter().map(|said| said.id).collect()
}

/// Break: keep the decisions of the first ask for good.
#[test]
fn a_decision_shows_at_the_next_ask_of_the_same_route() {
    let page = Page::open();
    let route = page.every_decision();
    assert_eq!(ids(&route.serve(Ask::default()).expect("none yet")), []);
    let said = page.says([cart()]);
    assert_eq!(ids(&route.serve(Ask::default()).expect("the first")), said);
}

/// Break: list the oldest first, leave out what was replaced, or name the last decision of a chain for each before it.
#[test]
fn every_decision_says_what_replaced_it() {
    let page = Page::open();
    let [red] = page.says([cart()])[..] else {
        panic!("one decision")
    };
    let again = |supersedes, settles: &str| Draft {
        supersedes: Some(supersedes),
        settles: settles.into(),
        ..cart()
    };
    let [blue] = page.says([again(red, "The cart is blue.")])[..] else {
        panic!("one decision")
    };
    let [white] = page.says([again(blue, "The cart is white.")])[..] else {
        panic!("one decision")
    };

    let all = page.decisions(Ask::default());

    let chain: Vec<_> = all
        .decisions
        .iter()
        .map(|said| (said.id, said.replaced_by))
        .collect();
    assert_eq!(
        chain,
        [(white, None), (blue, Some(white)), (red, Some(blue))]
    );
    let Some(OwnerSaid {
        day,
        task,
        words,
        settles,
        ..
    }) = all.decisions.last()
    else {
        panic!("three decisions")
    };
    assert_eq!(
        (
            day.to_string().as_str(),
            task.as_ref().map(|task| task.as_str())
        ),
        ("2026-12-17", Some("T-0001"))
    );
    let texts = [words, settles].map(|text| text.as_ref().map(Line::as_str));
    assert_eq!(texts, [Some("Yes, red."), Some("The cart is red.")]);
    assert_eq!((all.next, all.unread), (None, 0));
}

/// Break: list what another task recorded, or only what the task recorded itself.
#[test]
fn a_task_has_those_recorded_in_it_and_those_that_hold_for_it() {
    let page = Page::open();
    page.log("T-0002", 0, "local_manager", created());
    let elsewhere = |task: &str| {
        Reach::of(
            Level::Task {
                task: task.parse().expect("a task"),
                rows: Vec::new(),
            },
            Ends::Task,
        )
    };
    let recorded = page.says([
        Draft {
            reach: Some(company()),
            ..cart()
        },
        Draft {
            task: Some("T-0002".into()),
            reach: Some(elsewhere("T-0001").expect("a reach")),
            ..cart()
        },
        Draft {
            task: Some("T-0002".into()),
            ..cart()
        },
    ]);

    let its = page.decisions(Ask {
        task: Some("T-0001".parse().expect("a task")),
        before: None,
    });

    assert_eq!(ids(&its), [recorded[1], recorded[0]]);
}

/// A decision names its rows beside its text. Break: show a row's name there that the page holds back everywhere else.
#[test]
fn a_decision_names_no_row_that_the_page_may_not_name() {
    let page = Page::open();
    let rows = ["Oven", "ada@example.org"];
    let level = Level::Task {
        task: "T-0001".parse().expect("a task"),
        rows: rows.map(|row| row.parse().expect("a row")).into(),
    };
    page.says([Draft {
        reach: Reach::of(level, Ends::Task).ok(),
        ..cart()
    }]);
    let task = page.standing().remove(0);
    let named: Vec<String> = task.lists.decisions[0]
        .rows
        .iter()
        .map(ToString::to_string)
        .collect();
    assert_eq!(named, ["Oven"]);
}

/// Break: start the next piece at the last decision shown, leave `next` at one when nothing is left, or count a held
/// decision among those of a piece.
#[test]
fn a_long_list_comes_in_pieces() {
    let page = Page::open();
    let most = DecisionsRoute::MOST;
    // P-0012 is on the list.
    let nowhere = Draft {
        task: None,
        ..cart()
    };
    let recorded = page.says_often(nowhere, most + 2);

    let first = page.decisions(Ask::default());
    assert_eq!(
        (first.decisions.len(), first.next),
        (most, Some(recorded[1]))
    );
    let rest = page.decisions(Ask {
        before: first.next,
        task: None,
    });
    assert_eq!((ids(&rest), rest.next), (vec![recorded[0]], None));
}

/// Break: judge the shown texts alone, read a bare number by the task that recorded the decision alone and not by the
/// repository or the project it holds for or the task it is quoted from, or show a decision whose replacement is held
/// as one that holds.
#[test]
fn a_decision_that_names_a_held_thing_is_missing_with_what_it_replaced() {
    let page = Page::open();
    let [first] = page.says([cart()])[..] else {
        panic!("one decision")
    };
    page.says([Draft {
        supersedes: Some(first),
        words: "Do as T-0008 does.".into(),
        ..cart()
    }]);
    fs::write(
        page.home.path().join("tasks/T-0001/intake.md"),
        "Yes, red.\n",
    )
    .expect("a file");
    let shop = || Level::Repository("acme/shop".parse().expect("a repository"));
    let numbered = |level, source: &str| Draft {
        settles: "The cart is as in #71.".into(),
        task: None,
        source: source.parse().expect("a source"),
        reach: Reach::of(level, Ends::Replaced).ok(),
        ..cart()
    };
    page.says([
        Draft {
            reach: Reach::of(shop(), Ends::When("T-0008 is done".into())).ok(),
            ..cart()
        },
        Draft {
            task: Some("T-0008".into()),
            ..cart()
        },
        Draft {
            word: Some(Spoken {
                id: "W-0001".parse().expect("a word"),
                sentence: "Red, as T-0008 is.".into(),
                way: Way::Inside,
            }),
            ..cart()
        },
        numbered(shop(), "chat:1"),
        numbered(Level::Project("shop".parse().expect("a project")), "chat:1"),
        numbered(Level::Company, ".tasks/T-0001/intake.md:1"),
    ]);

    let all = page.decisions(Ask::default());

    assert_eq!((all.decisions, all.next, all.unread), (Vec::new(), None, 0));
}

/// Without a task's log nobody knows whose pull request a bare number is. Break: show the decision, count none, or count
/// only what was recorded in that task, and not what a decision of it replaced.
#[test]
fn a_decision_of_a_task_that_does_not_read_is_counted_with_what_it_replaced() {
    let page = Page::open();
    let nowhere = || Draft {
        task: None,
        ..cart()
    };
    let ids = page.says([nowhere(), nowhere()]);
    page.says([Draft {
        supersedes: Some(ids[0]),
        ..cart()
    }]);
    fs::write(page.home.path().join("tasks/T-0001").join(CURRENT), "{\n")
        .expect("a broken log");

    let all = page.decisions(Ask::default());

    let shown: Vec<_> = all.decisions.iter().map(|said| said.id).collect();
    assert_eq!((shown, all.unread), (vec![ids[1]], 2));
}
