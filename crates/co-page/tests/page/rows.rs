//! `page.rows`: how far each row of a plan is, what it comes after, and what stays off the page.

use std::{
    fs::{
        self,
        Permissions,
    },
    os::unix::fs::PermissionsExt as _,
    sync::Arc,
};

use co_core::{
    Build,
    FeatureSaid,
    Finished,
    Instead,
    Orbit,
    PrRow,
    PullRequestRef,
    RowMoved,
    daemon::Serves as _,
};
use co_fixtures::tasks::{
    linked,
    step,
};
use co_ledger::decisions::{
    Difference,
    Draft,
    On,
    Wanted,
    WordGiven,
};
use co_page::{
    OneTask,
    features::{
        FeatureCounts,
        Told,
        Unread,
    },
    plans::Progress,
    rows::{
        PlanRow,
        Rows,
        TaskPlan,
    },
};
use co_shown::Line;
use co_store::{
    raised::{
        Raised,
        RaisedId,
        Stands,
    },
    spec::{
        FeatureName,
        FeatureState,
    },
    task::Step,
};

use crate::{
    day::{
        Page,
        at,
        created,
        taken,
    },
    decisions::{
        cart,
        no_word,
    },
    tasks::{
        plan,
        texts,
    },
};

/// A plan of `rows`, each `task | owner | after | state`.
fn ordered(rows: &[&str]) -> String {
    let head = "| task | owner | after | state |\n|---|---|---|---|\n";
    let rows: String = rows.iter().map(|row| format!("| {row} |\n")).collect();
    format!("# Plan\n\n{head}{rows}")
}

impl Page {
    /// The route's answer for `task` over this company.
    fn rows(&self, task: &str) -> Result<Vec<PlanRow>, String> {
        self.plan_of(task).map(|Rows { rows, .. }| rows)
    }

    /// The route's whole answer for `task` over this company.
    fn plan_of(&self, task: &str) -> Result<Rows, String> {
        let route = TaskPlan {
            store: Arc::clone(self.store().reading()),
            questions: self.questions.clone(),
            build: Build::at(self.home.path().join("build")),
            staff: Arc::clone(&self.days.staff),
            screens: Arc::clone(&self.days.screens),
        };
        let ask = OneTask {
            task: task.parse().expect("a task"),
        };
        route.serve(ask).map_err(|refusal| refusal.to_string())
    }
}

/// `lines` with a space between two.
fn words(lines: &[Line]) -> String {
    lines.iter().map(Line::as_str).collect::<Vec<_>>().join(" ")
}

/// Break: leave out a closed row, call a row that waits for none a waiting one, give the second `Cart` the first one's
/// id, or call a row begun whose cell names a member though nobody took it.
#[test]
fn each_row_says_how_far_it_is_and_which_come_first() {
    let page = Page::open();
    page.hire("local_dev", "dev-1");
    let rows = [
        "Core the first | dev-1 | any | done",
        "Cart | dev-1 | any | done",
        "Till | dev-1 (took; was free (developer)) | any | open",
        "Cart again | free (developer) | Core, Till | open",
        "Sign | dev-1 (took; was free (developer)) | any | open",
        "Attic | dev-1 | any | dropped",
        "Porch | dev-1 | any | open",
        "Gate | dev-1 (took; was free (developer)) | any | held (the owner thinks it over)",
    ];
    page.write("T-0001", "plan.md", &ordered(&rows));

    let rows = page.rows("T-0001").expect("the rows");

    assert_eq!(
        texts(rows.iter().map(|row| &row.id)),
        [
            "Core", "Cart", "Till", "Cart~2", "Sign", "Attic", "Porch", "Gate"
        ]
    );
    let states: Vec<Progress> = rows.iter().map(|row| row.state).collect();
    let (done, held, waiting) = (Progress::Done, Progress::Held, Progress::Waiting);
    assert_eq!(
        states,
        [
            done,
            done,
            held,
            waiting,
            held,
            Progress::Dropped,
            waiting,
            waiting
        ]
    );
    let after: Vec<String> = rows.iter().map(|row| words(&row.after)).collect();
    assert_eq!(after, ["", "", "", "Core Till", "", "", "", ""]);
    let told: Vec<String> = rows.iter().map(|row| words(&row.words)).collect();
    assert_eq!(told, ["", "", "", "Core Till", "", "", "", ""]);
    let owners: Vec<usize> = rows.iter().map(|row| row.owners.len()).collect();
    assert_eq!(owners, [1, 1, 1, 0, 1, 1, 1, 1]);
}

/// Break: give a row off the scale the nearest number, or a row without one 0.
#[test]
fn each_row_says_how_much_work_it_is_where_its_plan_does() {
    let page = Page::open();
    page.hire("local_dev", "dev-1");
    let plan = "| task | owner | points | state |\n|---|---|---|---|\n| Core | dev-1 | 0 | open |\n\
                | Cart | dev-1 | 13 | open |\n| Till | dev-1 |  | open |\n| Sign | dev-1 | 4 | open |\n";
    page.write("T-0001", "plan.md", plan);

    let rows = page.rows("T-0001").expect("the rows");
    let points: Vec<Option<u8>> =
        rows.iter().map(|row| row.points.map(u8::from)).collect();
    assert_eq!(points, [Some(0), Some(13), None, None]);
}

/// A piece waits for no piece that is done with a note behind it, and an open one is held by none but what it names. Break: take
/// every row that is not closed for one others wait for.
#[test]
fn a_row_waits_for_none_that_is_done_with_a_note() {
    let page = Page::open();
    page.hire("local_dev", "dev-1");
    let rows = [
        "Core | dev-1 | any | done (live since noon)",
        "Cart | dev-1 (took; was free (developer)) | Core | open",
        "Till | dev-1 (took; was free (developer)) | any | open",
        "Sign | dev-1 (took; was free (developer)) | Till | open",
        "Lamp | dev-1 (took; was free (developer)) | any | open",
    ];
    page.write("T-0001", "plan.md", &ordered(&rows));

    let rows = page.rows("T-0001").expect("the rows");
    let states: Vec<Progress> = rows.iter().map(|row| row.state).collect();
    assert_eq!(
        states,
        [
            Progress::Done,
            Progress::Held,
            Progress::Held,
            Progress::Waiting,
            Progress::Held
        ]
    );
    let card = page.standing().remove(0);
    let holds: Vec<Option<&str>> = card
        .rows
        .iter()
        .map(|row| row.more.on_hold.as_ref().map(Line::as_str))
        .collect();
    assert_eq!(holds, [None; 4]);
}

/// Break: judge the name alone, so that a row with the secret behind its name still shows that name.
#[test]
fn a_row_whose_words_hold_a_secret_shows_none_of_them() {
    let page = Page::open();
    let secret = format!("npm_{}", "a1B2c3D4e5F6".repeat(3));
    let rows = [
        format!(
            "R1 **The cart reads {secret}.** It keeps its goods. | free (developer) | any | open"
        ),
        format!(
            "R2 **The till counts them.** It reads {secret}. | free (developer) | any | open"
        ),
    ];
    page.write(
        "T-0001",
        "plan.md",
        &ordered(&rows.each_ref().map(String::as_str)),
    );

    let rows = page.rows("T-0001").expect("the rows");

    assert_eq!(texts(rows.iter().map(|row| &row.label)), ["-", "-"]);
    assert!(rows.iter().all(|row| row.text.is_none()));
}

/// Break: give the last take of a row whatever its owner cell says, or the first take of two.
#[test]
fn a_row_says_since_when_its_taker_holds_it() {
    let page = Page::open();
    page.hire("local_dev", "dev-1");
    page.log("T-0001", 1, "local_dev", taken("Cart"));
    page.log("T-0001", 2, "local_dev", taken("Till"));
    page.log("T-0001", 3, "local_dev", taken("Cart"));
    let rows = [
        "**Cart** and more | dev-1 (took; was free (developer)) | any | open",
        "Till | dev-1 | any | open",
        "Sign | dev-1 (took; was free (developer)) | any | open",
    ];
    page.write("T-0001", "plan.md", &ordered(&rows));

    let rows = page.rows("T-0001").expect("the rows");

    let since: Vec<_> = rows.iter().map(|row| row.taken).collect();
    assert_eq!(since, [Some(at(3)), None, None]);
}

/// Breaks: leave out a row of another task, show one the list holds, or look for what a
/// row of another task waits for in this one.
#[test]
fn a_row_of_another_task_comes_first_where_the_after_cell_names_it() {
    let page = Page::open();
    page.log("T-0004", 0, "local_manager", created());
    let theirs = [
        "Ink | dev-1 | any | done",
        "Pen | dev-1 | any | open",
        "Prices | dev-1 | any | open",
        "Quill | dev-1 | any | open",
        "Nib | dev-1 | any | open",
        "Brush | dev-1 (took; was free (developer)) | Nib | open",
    ];
    page.write("T-0004", "plan.md", &ordered(&theirs));
    let rows = [
        "Nib | dev-1 | any | done",
        "Shelf | dev-1 | T-0004 Brush | open",
        "Cart | dev-1 | T-0004 Pen | open",
        "Till | dev-1 | T-0004 Ink, T-0004 Pen, T-0004 Ink | open",
        "Sign | dev-1 | `T-0004 Quill` | open",
        "Door | dev-1 | T-0004 Paint | open",
    ];
    page.write("T-0001", "plan.md", &ordered(&rows));

    let rows = page.rows("T-0001").expect("the rows");

    let elsewhere = |row: &PlanRow| {
        let first = row.elsewhere.iter();
        let first = first.map(|first| {
            (
                first.task.to_string(),
                first.row.as_str().to_owned(),
                first.state,
            )
        });
        first.collect::<Vec<_>>()
    };
    let ink = ("T-0004".to_owned(), "Ink".to_owned(), Progress::Done);
    let pen = ("T-0004".to_owned(), "Pen".to_owned(), Progress::Waiting);
    let quill = ("T-0004".to_owned(), "Quill".to_owned(), Progress::Waiting);
    let brush = ("T-0004".to_owned(), "Brush".to_owned(), Progress::Waiting);
    let first: Vec<_> = rows[1..].iter().map(elsewhere).collect();
    assert_eq!(
        first,
        [
            vec![brush],
            vec![pen.clone()],
            vec![ink, pen],
            vec![quill],
            vec![]
        ]
    );
    assert_eq!(words(&rows[5].words), "T-0004 Paint");
}

/// Breaks: work a row's state out without the questions, call a row whose request is open one that waits, ask for the
/// rows of a closed task as for those of an open one, or let one plan that cannot be read end the answer for every task.
#[test]
fn a_row_is_begun_once_all_it_waits_for_has_come() {
    let page = Page::open();
    for (id, stands) in [
        ("Q-0012", Stands::Ended(at(3))),
        (
            "Q-0013",
            Stands::Open {
                asker: "local_dev".to_owned(),
                what: "Which paint?".to_owned(),
                beside: Vec::new(),
            },
        ),
    ] {
        let asked = Raised {
            id: RaisedId::Question(id.parse().expect("an id")),
            to: "team-lead".to_owned(),
            since: at(2),
            blocks: false,
            stands,
        };
        page.questions.add("T-0001", asked);
    }
    let url = "https://github.com/acme/shop/pull/71";
    let row = PrRow {
        url: url.parse::<PullRequestRef>().expect("a link").into(),
        row: "Shelf".into(),
        beside: Vec::new(),
    };
    page.log("T-0001", 1, "local_dev", linked(url));
    page.log("T-0001", 1, "local_dev", row.into());
    page.log("T-0004", 0, "local_manager", created());
    page.write("T-0004", "plan.md", &plan(&["Ink | dev-1 | done"]));
    let shut = page.home.path().join("tasks/T-0004/plan.md");
    fs::set_permissions(&shut, Permissions::from_mode(0o000))
        .expect("a plan that cannot be read");
    let taken = "dev-1 (took; was free (developer))";
    let rows = [
        format!("Cart | {taken} | Q-0012 | open"),
        format!("Till | {taken} | Q-0013 | open"),
        format!("Sign | {taken} | T-0004 Ink | open"),
        format!("Shelf | {taken} | | open"),
        "Door | dev-1 | | done".to_owned(),
    ];
    let rows = rows.map(|row| format!("| {row} |\n")).concat();
    let table = format!("| task | owner | after | state |\n|---|---|---|---|\n{rows}");
    page.write("T-0001", "plan.md", &format!("# Plan\n\n{table}"));
    page.log("T-0002", 0, "local_manager", created());
    page.log(
        "T-0002",
        1,
        "local_manager",
        step(Step::Done, "all is live"),
    );
    page.write("T-0002", "plan.md", &format!("# Plan\n\n{table}"));
    let states = |task| {
        let rows = page.rows(task).expect("the rows");
        rows.iter().map(|row| row.state).collect::<Vec<_>>()
    };
    let (held, waiting, done) = (Progress::Held, Progress::Waiting, Progress::Done);

    assert_eq!(states("T-0001"), [held, waiting, waiting, held, done]);
    assert_eq!(states("T-0002"), [waiting, waiting, waiting, waiting, done]);
    let refused = page.rows("T-0004").expect_err("its own plan");
    assert!(refused.contains("cannot be read"), "{refused}");
}

/// Breaks: show a taken row that waits for the owner's word on a difference as one in work; or one that waits while the settings ask for
/// no word.
#[test]
fn a_row_in_work_waits_until_the_owner_agreed_to_its_difference() {
    let page = Page::open();
    let table = "| task | owner | feature | state |\n|---|---|---|---|\n\
                 | Cart | dev-1 (took; was free (developer)) | Paint | open |\n";
    page.write("T-0001", "plan.md", table);
    let paint = FeatureName {
        task: Some("T-0001".parse().expect("a task")),
        name: "Paint".to_owned(),
    };
    page.says([Draft {
        owes_word: true,
        wanted: Some(Wanted::Features(vec![paint.clone()])),
        ..cart()
    }]);
    let blue = Difference {
        id: "P-0001/d1".parse().expect("a difference"),
        on: On::Feature(paint),
        instead: Instead {
            proposed: "blue".to_owned(),
            why: "red is out".to_owned(),
        },
        rows: Vec::new(),
        not_built: false,
        finding: None,
        by: None,
    };
    page.word(WordGiven {
        otherwise: vec![blue],
        ..no_word()
    });
    let state = || page.rows("T-0001").expect("the rows")[0].state;

    assert_eq!(state(), Progress::Held, "it is switched off");
    page.asks_word();
    assert_eq!(state(), Progress::Waiting);
}

/// Break: leave out the place of a row, or show the one that a closed row had.
#[test]
fn a_row_says_on_which_orbit_it_was_placed() {
    let page = Page::open();
    page.write(
        "T-0001",
        "plan.md",
        &plan(&[
            "Cart | dev-1 | open",
            "Till | dev-1 | open",
            "Sign | dev-1 | done",
        ]),
    );
    for row in ["Till", "Sign"] {
        let moved = RowMoved {
            row: row.into(),
            to: Some(Orbit::Later),
            word: None,
        };
        page.log("T-0001", 1, "local_manager", moved.into());
    }
    let rows = page.rows("T-0001").expect("the rows");
    let orbits: Vec<Option<Orbit>> = rows.iter().map(|row| row.orbit).collect();
    assert_eq!(orbits, [None, Some(Orbit::Later), None]);
}

/// Break: tell a listed task from one that does not exist, or show a row that names what the list holds.
#[test]
fn what_the_list_holds_looks_like_nothing() {
    let page = Page::open();
    page.log("T-0004", 0, "local_manager", created());
    let theirs = [
        "Ink | dev-1 | done",
        "Prices | dev-1 | open",
        "Pen | dev-1 | open after Prices",
    ];
    page.write("T-0004", "plan.md", &plan(&theirs));
    page.write("T-0008", "plan.md", &plan(&["Cart | dev-1 | open"]));
    page.write(
        "T-0001",
        "plan.md",
        &ordered(&[
            "Cart | dev-1 | after #71 | open",
            "Till | dev-1 | any | open",
        ]),
    );

    let told = |task: &str| page.rows(task).map(|rows| rows.len());

    let ids = |task: &str| {
        let rows = page.rows(task).expect("the rows");
        texts(rows.iter().map(|row| &row.id)).join(" ")
    };
    assert_eq!(
        (ids("T-0001"), ids("T-0004")),
        ("Till".into(), "Ink".into())
    );
    let refused = |task: &str| told(task).expect_err("no task").replace(task, "it");
    assert_eq!(refused("T-0008"), refused("T-0999"));
}

/// A plan of `rows`, each `task | owner | feature | state`.
fn serving(rows: &[&str]) -> String {
    let rows: String = rows.iter().map(|row| format!("| {row} |\n")).collect();
    format!("| task | owner | feature | state |\n|---|---|---|---|\n{rows}")
}

/// Break: count a feature by another rule than the list, call one done whose sentence changed after its row ended, or
/// pass over the rows of another task.
#[test]
fn each_feature_says_how_far_it_is_and_the_counts_agree() {
    let page = Page::open();
    page.log("T-0002", 0, "local_manager", created());
    let spec = "## Chat\n\n| name | feature | state |\n|---|---|---|\n| Talk | A task has a chat. | |\n\
                | Files | Pictures open in it. | |\n| Old | It has a name. | done |\n| Said | It is loud. | done |\n\
                | Far | It is open anywhere. | |\n| None | It sings. | |\n";
    page.write("T-0001", "spec.md", spec);
    page.write(
        "T-0001",
        "plan.md",
        &serving(&[
            "Cart | dev-1 | Talk, Said | done",
            "Till | dev-1 | Files | open",
        ]),
    );
    page.write(
        "T-0002",
        "plan.md",
        &serving(&["Gate | dev-1 | T-0001/Far | held (a day)"]),
    );
    let cart = Finished {
        row: "Cart".into(),
        results: vec!["https://github.com/acme/shop/pull/7".into()],
        ..Finished::default()
    };
    page.log("T-0001", 1, "local_manager", cart.into());
    let said = FeatureSaid {
        names: ["Said".to_owned()].into(),
    };
    page.log("T-0001", 2, "local_manager", said.into());

    let answer = page.plan_of("T-0001").expect("the rows");

    let Some(Told::Read(features)) = answer.spec else {
        panic!("the features: {:?}", answer.spec);
    };
    let states: Vec<(&str, FeatureState)> = features
        .iter()
        .map(|feature| {
            (
                feature.name.as_ref().map_or("-", Line::as_str),
                feature.state,
            )
        })
        .collect();
    let (done, building, missing) = (
        FeatureState::Done,
        FeatureState::Building,
        FeatureState::Missing,
    );
    assert_eq!(
        states,
        [
            ("Talk", done),
            ("Files", building),
            ("Old", done),
            ("Said", missing),
            ("Far", building),
            ("None", missing),
        ]
    );
    assert_eq!(words(&answer.rows[0].features), "Talk Said");
    let task = page.standing().remove(0);
    let counts = FeatureCounts {
        done: 2,
        building: 2,
        missing: 2,
    };
    assert_eq!(task.more.spec, Some(Told::Read(counts)));
}

/// Break: take a file that cannot be read for one without features, or lose the rows with it.
#[test]
fn a_feature_file_that_cannot_be_read_says_so_and_keeps_the_rows() {
    let page = Page::open();
    page.write("T-0001", "plan.md", &serving(&["Cart | dev-1 | – | open"]));
    assert_eq!(page.plan_of("T-0001").expect("the rows").spec, None);
    assert_eq!(page.standing().remove(0).more.spec, None);

    page.write(
        "T-0001",
        "spec.md",
        "| name | feature |\n|---|---|\n| Talk | A chat. |\n",
    );

    let answer = page.plan_of("T-0001").expect("the rows");
    assert_eq!(answer.rows.len(), 1);
    assert_eq!(answer.spec, Some(Told::Unread(Unread::Unread)));
    assert_eq!(
        page.standing().remove(0).more.spec,
        Some(Told::Unread(Unread::Unread))
    );
}
