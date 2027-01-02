//! The rows that the daemon offers to idle members.

use co_fixtures::cost::Cost;
use co_messages::msg::acted::AskedAct;
use co_store::roster::{
    Began,
    Holds,
};

use super::*;
use crate::ten_rows::link_sample;

/// Breaks: offer it to both developers; offer it to an architect or a member of another harness; or offer it
/// at each pass.
#[test]
fn a_free_row_is_offered_by_the_daemon_alone_to_one_idle_developer() {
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
        assert_eq!(
            post.inbox(key),
            Vec::<String>::new(),
            "the command offers nothing"
        );
    }
    let offer = case.offer("C", row, &["dev-ring"]);
    assert_eq!(offers.next(), [("dev-ring".to_owned(), offer)]);
    assert_eq!(offers.next(), []);
}

/// Break: offer both to the same member, and the other rests beside a free row.
#[test]
fn two_rows_that_come_free_at_once_go_to_two_members() {
    let case = Case::new();
    case.daemon();
    for key in ["dev-a", "dev-b"] {
        case.hire(key, "developer");
    }
    let mut offers = case.offers();
    let rows = ["C", "D"].map(|id| {
        format!("| {id}. ring | free (developer) | `build/co/{id}.py` | 5 | open |")
    });
    case.plan(&format!("{POINTED}{}\n", rows.join("\n")));
    let c = case.offer("C", &rows[0], &["dev-a"]);
    let d = case.offer("D", &rows[1], &["dev-b"]);
    assert_eq!(
        offers.next(),
        [("dev-a", c), ("dev-b", d)].map(|(key, text)| (key.to_owned(), text))
    );
}

/// Breaks: offer the row by the staff's order, or first to the longest conversation.
#[test]
fn a_free_row_goes_to_the_shortest_conversation() {
    let case = Case::new();
    case.daemon();
    let sizes = [("dev-a", 900), ("dev-b", 100), ("dev-c", 500)];
    let _running = sizes.map(|(key, tokens)| {
        case.hire(key, "developer");
        let session = case.session(key, "idle");
        case.spent(&session, tokens);
        session
    });
    let mut offers = case.offers();
    let row = "| C. ring | free (developer) | `build/co/C.py` | 5 | open |";
    case.plan(&format!("{POINTED}{row}\n"));
    assert_eq!(
        offers.next(),
        [("dev-b".to_owned(), case.offer("C", row, &["dev-b"]))]
    );
}

/// Break: count no offers, and whoever rests as many rows come free at once reads them all.
#[test]
fn one_pass_offers_a_member_five_rows() {
    let case = Case::new();
    case.daemon();
    case.hire("dev-a", "developer");
    let mut offers = case.offers();
    let row = |id| {
        format!("| {id}. ring | free (developer) | `build/co/{id}.py` | 5 | open |\n")
    };
    let rows: String = ["C", "D", "E", "F", "G", "H"].map(row).concat();
    case.plan(&format!("{POINTED}{rows}"));
    assert_eq!(offers.next().len(), 5);
}

/// Break: write each offer down by itself, or read the plans anew for each.
#[test]
fn more_offers_of_one_pass_read_and_write_the_store_as_often() {
    let asked = |ids: &[&str]| {
        let case = Case::new();
        case.daemon();
        for key in ["dev-a", "dev-b"] {
            case.hire(key, "developer");
        }
        let mut offers = case.offers();
        let row = |id: &&str| {
            format!("| {id}. ring | free (developer) | `build/co/{id}.py` | 5 | open |\n")
        };
        let rows: String = ids.iter().map(row).collect();
        case.plan(&format!("{POINTED}{rows}"));
        case.commit_plan();
        let (told, cost) = Cost::of(&FakeGitHub::new(), || offers.next());
        assert_eq!(told.len(), ids.len());
        let named = case.file("events.jsonl").matches("\"piece-named\"").count();
        assert_eq!(named, ids.len(), "each is recorded");
        (cost.used.programs, cost.used.files)
    };
    assert_eq!(asked(&["C", "D", "E", "F"]), asked(&["C"]));
}

/// Break: record the offers of a pass together or not at all, and one task whose log takes no line has each offer made
/// again at the next pass.
#[test]
fn an_offer_that_is_not_recorded_keeps_no_other_from_it() {
    let case = Case::new();
    case.daemon();
    case.hire("dev-a", "developer");
    let mut offers = case.offers();
    let row = |id: &str| {
        format!(
            "{POINTED}| {id}. ring | free (developer) | `build/co/{id}.py` | 5 | open |\n"
        )
    };
    case.plan(&row("C"));
    let closed = case.folder.create("Bells", &session("local_manager")).id;
    let closed = case.folder.root().join(closed);
    fs::write(closed.join("plan.md"), row("D")).expect("its plan");
    case.commit_plan();
    let log = closed.join("events.jsonl");
    fs::set_permissions(&log, Permissions::from_mode(0o444))
        .expect("a log that takes no line");

    assert_eq!(offers.next().len(), 2);
    let named = "\"piece-named\"";
    assert!(case.file("events.jsonl").contains(named));
    assert!(!fs::read_to_string(&log).expect("the log").contains(named));
}

/// Breaks: tell the lead while a member is left to ask, again at each pass, or without what a member said; offer the row
/// again to one who heard, to two at once, or not at all to one who came to rest since; tell of a row that somebody took;
/// or count what was heard and said before the last take.
#[test]
fn a_free_row_nobody_takes_goes_to_the_next_member_and_then_to_its_lead() {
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
    let to = |key: &str| (key.to_owned(), case.offer("C", row, &[key]));
    assert_eq!(offers.next(), [to("dev-a")]);
    assert_eq!(offers.left(before), []);
    let due = offers.left_free.next.expect("the row comes up");
    let after = due.duration_since(before);
    assert!((2..=3).contains(&after.as_mins()), "{after}");
    let ran = case.co(
        "dev-a",
        &["take", &case.task, "C", "--not", "It needs a Mac."],
        "",
    );
    assert_eq!(
        (ran.code, ran.out),
        (Some(0), format!("{} C: left to others.\n", case.task))
    );
    case.commit_plan();
    assert_eq!(offers.left(due), [to("dev-b")], "no word to the lead yet");
    assert_eq!(offers.left(before), [], "dev-b has time to take it");
    let due = offers.left_free.next.expect("the row comes up again");
    let lead = |said: &str| {
        let text = format!(
            "Nobody took these free rows in the 3 minutes after the last member at rest heard of them. Change what keeps \
             members from them.\n- {} `C`: {said}",
            case.task
        );
        ("team-lead".to_owned(), text)
    };
    let said = "dev-a: It needs a Mac.; no reason from dev-b";
    assert_eq!(offers.left(due), [lead(said)]);
    assert_eq!(offers.left(due), []);
    case.hire("dev-c", "developer");
    case.commit_plan();
    assert_eq!(offers.left(due), [to("dev-c")], "it came to rest since");
    assert_eq!(offers.left(before), []);
    let due = offers.left_free.next.expect("the time of dev-c ends");
    assert_eq!(offers.left(due), [], "the lead heard of the row");

    let ran = case.co("dev-b", &["take", &case.task, "C"], "");
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    assert_eq!(
        (offers.next(), offers.left(due)),
        (vec![], vec![]),
        "it is taken"
    );
    let ran = case.co("manager", &["unassign", &case.task, "dev-b"], "");
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    case.commit_plan();
    let mut heard = Vec::new();
    let mut told = offers.next();
    for _ in 0..3 {
        let [(key, _)] = &told[..] else {
            panic!("one member at a time: {told:?}")
        };
        heard.push(key.clone());
        offers.left(before);
        let due = offers.left_free.next.expect("the row comes up again");
        told = offers.left(due);
    }
    assert_eq!(
        heard,
        ["dev-a", "dev-c", "dev-b"],
        "the one it was taken from comes last"
    );
    assert_eq!(told, [lead("no reason from dev-a, dev-b, dev-c")]);
}

/// Breaks: tell the lead that nobody took a row while a member who did not hear of it only ends a turn; or never, where that turn
/// waits for a person's answer.
#[test]
fn a_row_waits_for_a_member_whose_turn_runs_before_its_lead_hears() {
    let case = Case::new();
    case.daemon();
    for key in ["dev-a", "dev-b"] {
        case.hire(key, "developer");
    }
    let turn = case.session("dev-b", "busy");
    let main = case.folder.suite().root();
    git(main, &["init", "-q", "-b", "tasks"]);
    let build = main.join("build");
    link_sample(&build);
    let routing = build.join("routing.toml");
    let sample = fs::read_to_string(&routing).expect("the sample's routing");
    fs::remove_file(&routing).expect("the link to the sample's");
    let all = sample.replace("next_piece = []", "next_piece = \"all\"");
    fs::write(&routing, all).expect("the routing");
    let mut offers = case.offers_by(&Build::at(&build));
    let row = "| C. ring | free (developer) | `build/co/C.py` | 5 | open |";
    case.plan(&format!("{POINTED}{row}\n"));
    case.commit_plan();
    let to = |key: &str| (key.to_owned(), case.offer("C", row, &[key]));
    assert_eq!(offers.next(), [to("dev-a")]);
    offers.left(Timestamp::now());
    let due = offers.left_free.next.expect("the row comes up");
    assert_eq!(offers.left(due), [], "dev-b hears of it once its turn ends");
    drop(turn);
    let stuck = case.session("dev-b", "waiting");
    let told = offers.left(due);
    assert!(
        matches!(&told[..], [(lead, text)] if lead == "team-lead" && text.contains("Nobody took")),
        "{told:?}"
    );
    drop(stuck);
    assert_eq!(offers.left(due), [to("dev-b")]);
}

/// Break: write an offer down before its message is out, and where that fails its member counts as one that heard.
#[test]
fn an_offer_that_did_not_go_out_is_made_again() {
    let case = Case::new();
    case.daemon();
    case.hire("dev-a", "developer");
    let mut offers = case.offers();
    let row = "| C. ring | free (developer) | `build/co/C.py` | 5 | open |";
    case.plan(&format!("{POINTED}{row}\n"));
    case.commit_plan();
    let named = || case.file("events.jsonl").matches("\"piece-named\"").count();
    let mut unsaved = offers.told.clone();
    let lost = offers.duty.pass(&mut unsaved, Timestamp::now());
    assert_eq!(lost.expect("a pass").len(), 1);
    assert_eq!(named(), 0);
    let to = |key: &str| (key.to_owned(), case.offer("C", row, &[key]));
    assert_eq!(offers.next(), [to("dev-a")]);
    assert_eq!(named(), 1);

    case.hire("dev-b", "developer");
    case.commit_plan();
    offers.left(Timestamp::now());
    let due = offers.left_free.next.expect("the row comes up");
    let mut unsaved = offers.left.clone();
    let lost = offers.left_free.pass(&mut unsaved, due);
    assert_eq!(lost.expect("a pass").len(), 1);
    assert_eq!(named(), 1);
    assert_eq!(offers.left(due), [to("dev-b")]);
    assert_eq!(named(), 2);
}

/// Breaks: call the member and write nothing down, and the end of its turn names the same row to it once more; or write it at
/// each pass.
#[test]
fn a_call_to_the_one_member_a_row_names_is_written_down() {
    let case = Case::new();
    case.daemon();
    case.hire("dev-a", "developer");
    let mut offers = case.offers();
    case.plan(&format!(
        "{POINTED}| C. ring | only dev-a | `build/co/C.py` | 5 | open |\n"
    ));
    case.commit_plan();
    let named = || case.file("events.jsonl").matches("\"piece-named\"").count();
    let called = offers.next();
    assert!(
        matches!(&called[..], [(key, _)] if key.contains("dev-a") || key.contains("/C")),
        "{called:?}"
    );
    assert_eq!(named(), 1);
    assert_eq!(offers.next(), []);
    assert_eq!(named(), 1);
}

/// Breaks: record the word on a row that somebody has, or on one that is not there.
#[test]
fn only_a_free_row_is_left_to_others() {
    let case = Case::new();
    case.daemon();
    case.hire("dev-a", "developer");
    case.plan(&format!(
        "{POINTED}| C. ring | dev-b | `build/co/C.py` | 5 | open |\n"
    ));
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
    assert_eq!(
        offers.next(),
        [("dev-c".to_owned(), case.offer("C", row, &["dev-c"]))]
    );
}

/// Breaks: leave the small rows out of the offer, or name them without the sum; offer them again by themselves, and
/// dev-two is woken for row B; tell a lead that nobody took it while it goes beside row A; or leave a row that anybody
/// heard of lately out of a take, and dev-two gets row A alone.
#[test]
fn an_offer_ends_with_the_small_rows_for_the_same_pull_request_and_one_take_gives_both() {
    let case = Case::new();
    let _post = case.daemon();
    case.hire("dev-ring", "developer");
    case.hire("dev-two", "developer");
    let head =
        "| row | owner | files | after | points | state |\n|---|---|---|---|---|---|\n";
    case.plan(head);
    case.commit_plan();
    let mut offers = case.offers();
    let row = "| A | free (developer) | a.rs | | 2 | open |";
    case.plan(&format!(
        "{head}{row}\n| B | free (developer) | a.rs | | 1 | open |\n"
    ));
    case.commit_plan();
    let line = format!(
        "{row}\nThe take gives you these small ones for the same pull request too, 3 points in all: `B`."
    );
    let both = case.offer("A", &line, &["dev-ring"]);
    let both = both.replacen("A`.", "A --with B`.", 1);
    let to = |key: &str| [(key.to_owned(), both.clone())];
    assert_eq!(offers.next(), to("dev-ring"));
    assert_eq!(offers.left(Timestamp::now()), []);
    let due = offers.left_free.next.expect("both rows come up");
    assert_eq!(offers.left(due), to("dev-two"), "no lead hears of row B");
    let ran = case.co("dev-two", &["take", &case.task, "A"], "");
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    let plan = case.file("plan.md");
    assert_eq!(
        plan.matches("| dev-two (took; was free (developer)) |")
            .count(),
        2,
        "{plan}"
    );
}

/// A freed row goes to the developers with nothing to work on, the one with the fewest open points first; one whose
/// request waits for its reviews hears it. Breaks: name them as the staff has them, and dev-pr hears first; offer
/// every developer, and dev-row hears row D; count an open request as work, and dev-pr hears nothing; go by the session
/// alone, and dev-rest, whose turn ended with a row in work, hears row D, or dev-down, which is not there.
#[test]
fn a_freed_row_is_offered_to_developers_with_no_row_to_work_on() {
    let case = Case::new();
    case.daemon();
    for key in ["dev-pr", "dev-row", "dev-idle", "dev-rest", "dev-down"] {
        case.hire(key, "developer");
    }
    let running = [("dev-row", "busy"), ("dev-rest", "idle")];
    let _running = running.map(|(key, status)| case.session(key, status));
    let linked = PrLinked {
        url: pull(URL).into(),
        author: String::new(),
    };
    case.folder
        .append(
            &case.task,
            &session("local_dev-pr"),
            Body::from(linked),
            None,
        )
        .expect("dev-pr's open PR");
    let free = [
        ("C. ring", 5),
        ("E. bell", 5),
        ("F. gate", 3),
        ("G. door", 5),
    ]
    .map(|(label, points)| {
        format!("| {label} | free (developer) | `build/co/cli.py` | {points} | open |\n")
    });
    case.plan(&format!("{POINTED}{}", free.concat()));
    for (key, row) in [
        ("dev-row", "C"),
        ("dev-pr", "E"),
        ("dev-rest", "F"),
        ("dev-down", "G"),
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
    let mut told = offers.next();
    for key in ["dev-idle", "dev-pr"] {
        assert_eq!(told, [(key.to_owned(), case.offer("D", row, &[key]))]);
        offers.left(Timestamp::now());
        let due = offers.left_free.next.expect("the row comes up");
        told = offers.left(due);
    }
    let more = told.iter().any(|(key, _)| key.starts_with("dev-"));
    assert!(!more, "nobody else hears of it: {told:?}");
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
    assert!(
        ran.out.contains("is no longer its developer"),
        "{}",
        ran.err
    );
    let plan = case.file("plan.md");
    let freed = plan
        .lines()
        .find(|line| line.starts_with("| C."))
        .expect("the row");
    assert_eq!(
        offers.next(),
        [("dev-ring".to_owned(), case.offer("C", freed, &["dev-ring"]))]
    );
}

/// Breaks: name whoever gave the row back first, as one who waits for an answer is; or offer it to that one later.
#[test]
fn a_row_given_back_is_offered_at_once_to_all_but_its_member() {
    let case = Case::new();
    case.daemon();
    case.hire("manager", "manager");
    case.hire("dev-new", "developer");
    case.hire("dev-ring", "developer");
    case.plan(&format!(
        "{POINTED}| C. ring | free (developer) | `build/co/cli.py` | 5 | open |\n"
    ));
    let ran = case.co("dev-new", &["take", &case.task, "C"], "");
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    let mut offers = case.offers();
    let row = format!("{}/C", case.task);
    let ran = case.co(
        "dev-new",
        &["leave", &row, "--back", "Another row comes first."],
        "",
    );
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    case.commit_plan();
    let before = Timestamp::now();
    let plan = case.file("plan.md");
    let freed = plan
        .lines()
        .find(|line| line.starts_with("| C."))
        .expect("the row");
    assert_eq!(
        offers.next(),
        [("dev-ring".to_owned(), case.offer("C", freed, &["dev-ring"]))]
    );
    assert_eq!(offers.left(before), []);
    let due = offers.left_free.next.expect("the row comes up");
    let told: Vec<String> = offers.left(due).into_iter().map(|(key, _)| key).collect();
    assert_eq!(
        told,
        ["team-lead"],
        "nobody took it, and it stays no offer for dev-new"
    );
}

impl Case {
    /// The member `key` has an open request for `row`.
    fn requested(&self, key: &str, row: &str) {
        let linked = PrLinked {
            url: pull(URL).into(),
            author: String::new(),
        };
        let its_row = PrRow {
            url: pull(URL).into(),
            row: row.to_owned(),
            beside: Vec::new(),
        };
        let writer = session(&format!("local_{key}"));
        for body in [Body::from(linked), Body::from(its_row)] {
            let written = self.folder.append(&self.task, &writer, body, None);
            written.expect("the open request for the row");
        }
    }
}

/// Breaks: rank whoever goes on with the open request of a row given back like every other taker; or tell them nothing.
#[test]
fn a_row_given_back_is_offered_first_to_whoever_goes_on_with_its_request() {
    let case = Case::new();
    let post = case.daemon();
    for key in ["dev-new", "dev-ring", "dev-two"] {
        case.hire(key, "developer");
    }
    case.plan(&format!(
        "{POINTED}| C. ring | free (developer) | `build/co/cli.py` | 5 | open |\n"
    ));
    let ran = case.co("dev-new", &["take", &case.task, "C"], "");
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    case.requested("dev-new", "C");
    let mut offers = case.offers();
    let row = format!("{}/C", case.task);
    let back = [
        "leave",
        &row,
        "--back",
        "Another row comes first.",
        "--request",
        "dev-two",
    ];
    let ran = case.co("dev-new", &back, "");
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    let [(kind, told)] = &post.mail(&row)[..] else {
        panic!("one message at the row");
    };
    let row = format!("{}/C", case.task).parse().unwrap();
    assert_eq!(
        *kind,
        Kind::Ask(AnsweredBy::Acts(vec![AskedAct::Take(row)])),
        "their take of it ends the ask"
    );
    let take = format!(
        "`co take {} C` makes the row and that request yours",
        case.task
    );
    assert!(
        told.contains("Another row comes first.") && told.contains(&take),
        "{told}"
    );
    let plan = case.file("plan.md");
    let freed = plan
        .lines()
        .find(|line| line.starts_with("| C."))
        .expect("the row");
    let offer = case.offer("C", freed, &["dev-two"]);
    assert_eq!(offers.next(), [("dev-two".to_owned(), offer)]);
}

/// Breaks: pass over the member whose chat is on the row because another one of theirs is in work; or offer it to somebody else
/// beside them.
#[test]
fn a_row_given_back_is_offered_to_whoever_mends_it_though_they_have_another() {
    let case = Case::new();
    case.daemon();
    for key in ["dev-new", "dev-ring", "dev-two"] {
        case.hire(key, "developer");
    }
    case.plan(&format!(
        "{POINTED}| B. bell | free (developer) | `build/co/bell.py` | 5 | open |\n\
         | C. ring | free (developer) | `build/co/cli.py` | 5 | open |\n"
    ));
    for (key, row) in [("dev-two", "B"), ("dev-new", "C")] {
        let ran = case.co(key, &["take", &case.task, row], "");
        assert_eq!(ran.code, Some(0), "{}", ran.err);
    }
    case.requested("dev-new", "C");
    let row = format!("{}/C", case.task);
    let at: At = "2026-12-17T10:00:00+00:00".parse().expect("a moment");
    case.staff(Change::Began(Began {
        at,
        session: "local_dev-two".to_owned(),
        conversation: "c-two".to_owned(),
        empty: true,
    }));
    case.staff(Change::Holds(Holds {
        at,
        session: "local_dev-two".to_owned(),
        conversation: "c-two".to_owned(),
        actions: vec![format!("developer/work/{row}").parse().expect("its work")],
        begun: false,
        given: Vec::new(),
    }));
    let mut offers = case.offers();
    let back = [
        "leave",
        &row,
        "--back",
        "dev-two mends it.",
        "--request",
        "dev-two",
    ];
    let ran = case.co("dev-new", &back, "");
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    let told: Vec<String> = offers.next().into_iter().map(|(key, _)| key).collect();
    assert_eq!(told, ["dev-two"]);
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
        "{} row `C` is free, and no member can take it: send it to one.\nOnly dev-new could, who had it last.",
        case.task
    );
    assert_eq!(offers.next(), [("team-lead".to_owned(), text)]);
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
    assert_eq!(offers.next(), [("team-lead".to_owned(), text)]);
}

/// Break: count a member that was put to rest as free.
#[test]
fn who_was_put_to_rest_is_not_free_between_two_turns() {
    let case = Case::new();
    case.daemon();
    for key in ["dev-free", "dev-rest"] {
        case.hire(key, "developer");
    }
    case.staff(Change::Rest(Rest {
        at: "2026-12-17T10:30:00+00:00".parse().expect("a moment"),
        name: "dev-rest".to_owned(),
        by: "local_manager".to_owned(),
        why: "little is left of its plan".to_owned(),
        size: None,
    }));
    case.plan(POINTED);
    case.commit_plan();
    let mut offers = case.offers();
    let row = "| D. docs | free (developer) | `docs/flow.md` | 2 | open |";
    case.plan(&format!("{POINTED}{row}\n"));
    case.commit_plan();
    let offer = case.offer("D", row, &["dev-free"]);
    assert_eq!(offers.next(), [("dev-free".to_owned(), offer)]);
}
