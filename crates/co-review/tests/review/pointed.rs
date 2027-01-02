//! What an author is asked about each point of the owner that a row of its request builds, and who judges the answer.

use std::{
    collections::BTreeMap,
    fs,
};

use co_core::{
    Assigned,
    PlanSplit,
    PointAnswered,
    PrLinked,
    PrRow,
    PrTagged,
    QuestionId,
    ScopePlaces,
};
use co_fixtures::tasks::{
    HEAD,
    URL,
    pull,
};
use co_ledger::decisions::{
    Decision,
    Wanted,
};
use co_messages::question::Whom;
use co_review::answers::{
    CodeChecks,
    NoCallers,
};
use co_store::{
    log::LogRow as _,
    raised::Answer,
    spec::FeatureName,
};

use crate::{
    answers::{
        self,
        Case,
        Changed,
        Elsewhere,
        Entry,
        ONE,
        Place,
    },
    bonded::SET,
    fixture::Outcome,
    merge,
};

/// One question for each point.
const POINTS: &str = r#"
author = "Answer each."
asked_at_once = { small = 5, large = 5, lines = 10 }
[points.question]
name = "as-asked"
text = "Is it built as the owner asked?"
card = "cards/developer.md:4"
"#;

/// The first point's answer, by its place.
pub(crate) const FIRST: Entry = Entry {
    set: "points",
    place: Place::One(1),
    question: "as-asked",
    shown: None,
    cannot: None,
    held: None,
    finding: None,
    mended: None,
    changed: None,
    elsewhere: None,
};

/// The second point's answer.
const SECOND: Entry = Entry {
    place: Place::One(2),
    ..FIRST
};

/// Each point built as asked.
pub(crate) const AS_ASKED: [Entry; 2] = [
    Entry {
        shown: Some("src/net.rs:1"),
        ..FIRST
    },
    Entry {
        shown: Some("src/net.rs:1"),
        ..SECOND
    },
];

/// A judge's word on each answer.
pub(crate) const HELD: [Entry; 2] = [
    Entry {
        held: Some(true),
        ..FIRST
    },
    Entry {
        held: Some(true),
        ..SECOND
    },
];

impl Case {
    /// PR 9 is for the row `Stream`, which names the feature `Marks`. P-0001 asks for `Marks` with the owner's words and
    /// for `Talk`, which no row of PR 9 names; P-0002 asks for `Marks` with no words named.
    pub(crate) fn of_points() -> Outcome<Case> {
        Case::of_points_and("off")
    }

    /// The same, whose calls are asked about in `mode`.
    fn of_points_and(mode: &str) -> Outcome<Case> {
        let case = Case::unnamed(mode)?;
        case.names_its_row()?;
        Ok(case)
    }

    /// The author says that PR 9 is for the row `Stream`.
    fn names_its_row(&self) -> Outcome {
        let row = PrRow {
            url: pull(URL).into(),
            row: "Stream".to_owned(),
            beside: Vec::new(),
        };
        self.desk.write_as("local_developer", row)
    }

    /// The same before PR 9 names its row.
    pub(crate) fn unnamed(mode: &str) -> Outcome<Case> {
        let case = Case::open(mode)?;
        case.set("questions.toml", POINTS)?;
        let plan = "| task | owner | files | feature | state |\n|---|---|---|---|---|\n\
                    | Stream: it runs [no build] | dry-developer | acme/app | Marks | open |\n\
                    | Later: it shows later [no build] | dry-peer | acme/app | Marks | open |\n\
                    | Alone: it stands alone [no build] | dry-peer | acme/app | | open |\n";
        fs::write(case.desk.path("plan.md"), plan)?;
        let task = &case.desk.task;
        let feature = |name: &str| -> Outcome<FeatureName> {
            Ok(FeatureName {
                task: Some(task.parse()?),
                name: name.to_owned(),
            })
        };
        let marks = feature("Marks")?;
        let decisions = [
            (
                "P-0001",
                vec![marks.clone(), feature("Talk")?],
                BTreeMap::from([(marks.clone(), "Show the marks".to_owned())]),
            ),
            ("P-0002", vec![marks, feature("Talk")?], BTreeMap::new()),
        ];
        let mut lines = String::new();
        for (id, features, parts) in decisions {
            let decision = Decision {
                id: id.parse()?,
                at: "2026-12-01T10:00:00+00:00".parse()?,
                said: "2026-12-01".parse()?,
                words: "Show the marks. Talk too.".to_owned(),
                settles: format!("what {id} asks"),
                task: Some(task.clone()),
                source: format!(".tasks/{task}/intake.md:1").parse()?,
                supersedes: None,
                owes_word: false,
                reach: None,
                keeps: None,
                wanted: Some(Wanted::Features(features)),
                parts,
                named: Vec::new(),
                word: None,
                message: None,
                question: None,
                by: None,
                asked: None,
            };
            lines += &(decision.log_line().line()? + "\n");
        }
        let folder = case.desk.store().root().join("decisions");
        fs::create_dir_all(&folder)?;
        fs::write(folder.join("events.jsonl"), lines)?;
        Ok(case)
    }

    /// The author of PR 9 builds P-0001.1 as a count, which the owner is asked about, and P-0002.1 as asked.
    pub(crate) fn answers_as_designed(&self) -> Outcome {
        let changed = Entry {
            changed: Some(Changed {
                proposed: "a count",
                why: "a list is long",
            }),
            ..FIRST
        };
        let [_, second] = AS_ASKED;
        self.link("developer", Some(&[changed, second]))?;
        Ok(())
    }

    /// Why the request stays a draft; empty where nothing keeps it.
    fn held_back(&self) -> Outcome<String> {
        let pr = self.github.prs.get(URL).ok_or("the request")?;
        let co = self.desk.co("developer");
        Ok(co
            .stays_draft(&self.github, pr, &NoCallers, CodeChecks::default())?
            .unwrap_or_default())
    }

    /// A merge of PR 9 needs a review of the developer, the team lead and the architect.
    pub(crate) fn seats(&self) -> Outcome {
        let seat = PrTagged {
            url: pull(URL).into(),
            importance: "design:architect".to_owned(),
            groups: ["developer", "team-lead", "architect"]
                .map(|role| vec![role.to_owned()])
                .to_vec(),
            holds: ScopePlaces::default(),
            without: Vec::new(),
        };
        self.desk.write_as("local_developer", seat)
    }

    /// Why the approve of `key` with `answers` is refused; empty where it goes through.
    pub(crate) fn approve(&self, key: &str, answers: &[Entry]) -> Outcome<String> {
        let weighed = self.weigh(key, &[], answers)?;
        Ok(weighed
            .refused
            .map(|why| why.to_string())
            .unwrap_or_default())
    }
}

/// Breaks: ask about a feature that no row of the request names; ask nothing; leave out the owner's words, or a
/// decision's whole words where nobody named a point's part; let the request go ready with a point open; or hold it
/// back once each is answered.
#[test]
fn a_request_waits_until_its_author_answered_each_point() -> Outcome {
    let case = Case::of_points()?;
    let task = &case.desk.task;
    let why = case.held_back()?;
    let first = format!("1. P-0001.1 {task}/Marks: \"Show the marks\": as-asked");
    let second = format!(
        "2. P-0002.1 {task}/Marks, one of 2 features, under all the owner's words of the decision, since nobody named \
         its part: \"Show the marks. Talk too.\": as-asked"
    );
    assert!(why.contains(&first), "{why}");
    assert!(why.contains(&second), "{why}");
    assert!(!why.contains(&format!("{task}/Talk")), "{why}");
    assert!(why.contains("Is it built as the owner asked?"), "{why}");

    assert!(
        case.link("developer", Some(&AS_ASKED[..1]))?
            .contains(&second)
    );
    assert!(!case.held_back()?.is_empty(), "the second point is open");
    let done = format!("each question on {URL} is answered.\n");
    assert_eq!(case.link("developer", Some(&AS_ASKED[1..]))?, done);
    assert_eq!(case.held_back()?, "");
    Ok(())
}

/// Break: keep what a head was asked before its request named its row, and the points of that row can't be answered there.
#[test]
fn a_row_named_after_the_link_brings_its_points_to_the_same_head() -> Outcome {
    // A call that is asked about has the first place, and the points have those after it.
    for (mode, places) in [("off", [1, 2]), ("held", [2, 3])] {
        let case = Case::unnamed(mode)?;
        assert!(!case.link("developer", None)?.contains("P-0001.1"));
        case.names_its_row()?;
        let [first, second] = AS_ASKED;
        let [one, two] = places.map(Place::One);
        let built = [
            Entry {
                place: one,
                ..first
            },
            Entry {
                place: two,
                ..second
            },
        ];
        let told = case.link("developer", Some(&built))?;
        assert!(!told.contains("P-0001.1"), "{told}");
        let why = case.held_back()?;
        assert!(!why.contains("P-0001.1"), "{why}");
    }
    Ok(())
}

/// Break: count the points among the questions that a change is asked at one time, and neither the request nor its approve
/// waits for them.
#[test]
fn no_limit_puts_a_point_off() -> Outcome {
    let case = Case::of_points()?;
    case.seats()?;
    let one = POINTS.replace("small = 5, large = 5", "small = 1, large = 1");
    case.set("questions.toml", &format!("{one}{SET}"))?;
    let why = case.held_back()?;
    let refused = case.approve("team-lead", &[])?;
    for asked in ["Who calls it?", "P-0001.1", "P-0002.1"] {
        assert!(why.contains(asked), "{asked}: {why}");
    }
    assert!(refused.starts_with("approve refused"), "{refused}");
    assert!(refused.contains("P-0001.1"), "{refused}");
    Ok(())
}

/// Breaks: take `cannot` for a point; take a change without what or why; leave a point to a row that is not open or does
/// not name its feature; or keep the answer as words alone.
#[test]
fn a_point_is_built_as_asked_changed_or_left_to_an_open_row_that_names_it() -> Outcome {
    let case = Case::of_points()?;
    let refused = |answer: Entry| -> Outcome<String> {
        Ok(case
            .link("developer", Some(&[answer]))
            .err()
            .map(|error| error.to_string())
            .unwrap_or_default())
    };
    let words = refused(Entry {
        cannot: Some("changed: the marks show as a count"),
        ..FIRST
    })?;
    assert!(words.contains("not with cannot"), "{words}");
    let changed = |proposed, why| Entry {
        changed: Some(Changed { proposed, why }),
        ..FIRST
    };
    let blank = refused(changed("the marks show as a count", " "))?;
    assert!(blank.contains("`proposed`, and `why`"), "{blank}");
    let left = |row| Entry {
        elsewhere: Some(Elsewhere {
            row,
            why: "it waits",
        }),
        ..FIRST
    };
    let gone = refused(left("Gone"))?;
    assert!(gone.contains("Gone is no open row of"), "{gone}");
    let alone = refused(left("Alone"))?;
    assert!(alone.contains("Alone does not name"), "{alone}");
    assert_eq!(refused(left("Later"))?, "");
    assert_eq!(
        refused(changed("the marks show as a count", "a list is long"))?,
        ""
    );
    let kept = case.record()?;
    assert!(
        kept.contains(r#""point": {"changed": {"proposed": "the marks show as a count", "why": "a list is long"}}"#),
        "{kept}"
    );
    Ok(())
}

/// Breaks: let another role judge the points; let the lead judge where it wrote the row; let the lead's approve through
/// with a point unjudged; or hold the developer's approve back for the points.
#[test]
fn the_lead_judges_the_points_or_an_architect_where_the_lead_wrote_the_row() -> Outcome {
    let case = Case::of_points()?;
    case.seats()?;
    case.link("developer", Some(&AS_ASKED))?;
    let other = case
        .approve("peer", &HELD)
        .expect_err("a developer judges no point");
    assert!(
        other
            .to_string()
            .contains("the team-lead judges the author's answers about points"),
        "{other}"
    );
    assert_eq!(
        case.approve("peer", &[])?,
        "",
        "the developer judges no point"
    );
    let unjudged = case.approve("team-lead", &[])?;
    assert!(unjudged.starts_with("approve refused"), "{unjudged}");
    assert_eq!(case.approve("team-lead", &HELD)?, "");

    let case = Case::of_points()?;
    case.seats()?;
    case.link("developer", Some(&AS_ASKED))?;
    let split = PlanSplit {
        rows: vec!["Stream".to_owned()],
        answer: None,
    };
    case.desk.write_as("team-lead", split)?;
    let lead = case
        .approve("team-lead", &HELD)
        .expect_err("the lead wrote the row");
    assert!(
        lead.to_string()
            .contains("the architect judges the author's answers about points"),
        "{lead}"
    );
    assert_eq!(case.approve("architect", &HELD)?, "");
    Ok(())
}

/// Break: leave the points to a role that no review of the change is of, and its merge waits for a judgement that
/// nobody is asked for.
#[test]
fn whoever_reads_the_change_judges_the_points_where_no_other_role_is_called() -> Outcome {
    let mut case = Case::of_points()?;
    case.desk = case.desk.read_by_the_lead_alone();
    case.link("developer", Some(&AS_ASKED))?;
    let split = PlanSplit {
        rows: vec!["Stream".to_owned()],
        answer: None,
    };
    case.desk.write_as("team-lead", split)?;
    let unjudged = case.approve("team-lead", &[])?;
    assert!(unjudged.starts_with("approve refused"), "{unjudged}");
    assert_eq!(case.approve("team-lead", &HELD)?, "");
    Ok(())
}

/// Break: take the first lead for the one who runs the task though it is switched off, and the lead who wrote the row in its
/// place judges the answers about it.
#[test]
fn an_architect_judges_where_the_lead_in_the_place_of_one_who_is_off_wrote_the_row()
-> Outcome {
    let case = Case::of_points()?;
    case.seats()?;
    case.link("developer", Some(&AS_ASKED))?;
    case.desk
        .hire_as("team-lead", "dry-team-lead", "team-lead", "claude")?;
    let off = "[[limit]]\nmember = \"dry-team-lead\"\nnever = \"anything\"\nreason = \"rests\"\n";
    case.set("limits.toml", off)?;
    let deputy = Assigned {
        role: "team-lead".to_owned(),
        member: "local_deputy".to_owned(),
        name: "dry-deputy".to_owned(),
        repo: None,
        reviews: String::new(),
    };
    case.desk.write_as("manager", deputy)?;
    let split = PlanSplit {
        rows: vec!["Stream".to_owned()],
        answer: None,
    };
    case.desk.write_as("deputy", split)?;
    let lead = case
        .approve("deputy", &HELD)
        .expect_err("the lead wrote the row");
    assert!(
        lead.to_string()
            .contains("the architect judges the author's answers about points"),
        "{lead}"
    );
    assert_eq!(case.approve("architect", &HELD)?, "");
    Ok(())
}

/// Breaks: let the author judge the points of its own request where it holds the role that judges them.
#[test]
fn the_author_never_judges_the_points_of_its_own_request() -> Outcome {
    let case = Case::of_points()?;
    case.seats()?;
    let split = PlanSplit {
        rows: vec!["Stream".to_owned()],
        answer: None,
    };
    case.desk.write_as("team-lead", split)?;
    let linked = PrLinked {
        url: pull(URL).into(),
        author: String::new(),
    };
    case.desk.write_as("architect", linked)?;
    let row = PrRow {
        url: pull(URL).into(),
        row: "Stream".to_owned(),
        beside: Vec::new(),
    };
    case.desk.write_as("architect", row)?;
    case.link("architect", Some(&AS_ASKED))?;
    let own = case
        .approve("architect", &HELD)
        .expect_err("the architect wrote the request");
    assert!(
        own.to_string()
            .contains("is yours, and its author judges none of its answers"),
        "{own}"
    );
    Ok(())
}

/// Break: let the lead judge the points of a request it opened, though another member wrote its row; nobody could, since
/// the lead's own approve fills no seat.
#[test]
fn an_architect_judges_the_points_of_a_request_that_the_lead_opened() -> Outcome {
    let case = Case::of_points()?;
    case.seats()?;
    let linked = PrLinked {
        url: pull(URL).into(),
        author: String::new(),
    };
    case.desk.write_as("team-lead", linked)?;
    let row = PrRow {
        url: pull(URL).into(),
        row: "Stream".to_owned(),
        beside: Vec::new(),
    };
    case.desk.write_as("team-lead", row)?;
    case.link("team-lead", Some(&AS_ASKED))?;
    assert_eq!(case.approve("architect", &HELD)?, "");
    Ok(())
}

/// An older co, or an ask that got lost, leaves a changed point without its question. Break: let the approve through there.
#[test]
fn a_changed_point_that_nobody_asked_about_holds_the_approve_back() -> Outcome {
    let case = Case::of_points()?;
    case.seats()?;
    case.answers_as_designed()?;
    let record = case.desk.store().root().join(case.record_path());
    let kept = fs::read_to_string(&record)?;
    let unasked = kept.replace(r#", "asked": "Q-0101""#, "");
    assert_ne!(unasked, kept, "{kept}");
    fs::write(&record, unasked)?;

    let lead = case.approve("team-lead", &HELD)?;
    assert!(
        lead.contains("nobody asked the owner about P-0001.1"),
        "{lead}"
    );
    Ok(())
}

/// Breaks: let the lead's approve through before the owner said yes; ask him again of the same
/// proposal, or not of another one; or take his no, or a question taken back, for a yes; or keep
/// from the lead what he adds to it.
#[test]
fn a_changed_point_waits_until_the_owner_says_yes() -> Outcome {
    let case = Case::of_points()?;
    case.seats()?;
    let changes = |proposed, why| {
        let changed = Entry {
            changed: Some(Changed { proposed, why }),
            ..FIRST
        };
        case.link("developer", Some(&[changed]))
    };
    case.link("developer", Some(&AS_ASKED[1..]))?;
    let put = |n: usize| case.desk.owner.0.borrow().get(n).cloned();
    let refused = [
        Entry {
            changed: Some(Changed {
                proposed: "a count",
                why: "a list is long",
            }),
            ..FIRST
        },
        AS_ASKED[0],
    ];
    assert!(case.link("developer", Some(&refused)).is_err());
    assert_eq!(put(0), None, "the owner hears of no refused answer");
    changes("a count", "a list is long")?;
    let first = put(0).ok_or("a question to the owner")?;
    assert_eq!(
        first.about.to_string(),
        format!("{}/Stream", case.desk.task)
    );
    assert_eq!(first.point.to_string(), "P-0001.1");
    assert_eq!(
        (first.proposed.as_str(), first.why.as_str()),
        ("a count", "a list is long")
    );
    assert_eq!(first.request, Some(pull(URL)));
    assert_eq!(first.told, [], "the lead, who judges it, hears it anyway");
    let answers = |id: &str, answer: Answer| -> Outcome {
        let id = id.parse::<QuestionId>()?;
        case.desk.questions.1.replace(vec![(id, answer)]);
        Ok(())
    };
    let words = |words: &str| Answer::Words(words.to_owned());

    assert_eq!(
        case.approve("peer", &[])?,
        "",
        "the developer judges no point"
    );
    let open = case.approve("team-lead", &HELD)?;
    assert!(
        open.contains("Q-0101 waits for the owner's answer"),
        "{open}"
    );
    answers("Q-0101", words("no, show the list"))?;
    let no = case.approve("team-lead", &HELD)?;
    assert!(no.contains("the owner did not say yes to Q-0101"), "{no}");
    changes("a count", "it is short")?;
    assert_eq!(put(1), None, "the same proposal is asked once");
    answers("Q-0101", Answer::TakenBack)?;
    let back = case.approve("team-lead", &HELD)?;
    assert!(
        back.contains("Q-0101 about") && back.contains("was taken back"),
        "{back}"
    );
    changes("a count", "it is short")?;
    assert!(put(1).is_some(), "a question taken back is asked anew");
    changes("a sum", "it is short")?;
    assert!(put(2).is_some(), "another proposal is another question");
    answers("Q-0102", words("yes"))?;
    let other = case.approve("team-lead", &HELD)?;
    assert!(other.contains("Q-0103 waits"), "{other}");
    answers("Q-0103", words("Yes, but name the largest"))?;
    let agreed = case.weigh("team-lead", &[], &HELD)?;
    assert!(agreed.refused.is_none(), "{agreed:?}");
    assert!(
        agreed
            .said
            .contains("The owner answered: “Yes, but name the largest”"),
        "{agreed:?}"
    );
    Ok(())
}

/// Break: count the points among the questions that a change is asked at one time, and its merge passes over them.
#[test]
fn a_merge_waits_for_a_point_whatever_the_limit() -> Outcome {
    let mut case = Case::of_points()?;
    let one = POINTS.replace("small = 5, large = 5", "small = 1, large = 1");
    case.set("questions.toml", &format!("{one}{SET}"))?;
    case.github = merge::github();
    case.push(HEAD, ONE);
    case.desk = case.desk.approved(URL)?.later();
    let caller = Entry {
        set: "public",
        question: "caller",
        shown: Some("src/net.rs:1"),
        ..FIRST
    };
    let left = case.link("developer", Some(&[caller]))?;
    assert!(!left.contains("Who calls it?"), "{left}");
    let stops = case.stops()?;
    assert!(
        stops
            .iter()
            .any(|stop| stop.why.contains("wait for the author's answers")),
        "{stops:?}"
    );
    Ok(())
}

/// Break: let a merge pass over the owner's answer.
#[test]
fn a_merge_of_a_changed_point_waits_until_the_owner_says_yes() -> Outcome {
    let mut case = Case::of_points()?;
    case.github = merge::github();
    case.push(HEAD, ONE);
    case.desk = case.desk.approved(URL)?.later();
    let changed = Entry {
        changed: Some(Changed {
            proposed: "a count",
            why: "a list is long",
        }),
        ..FIRST
    };
    case.link("developer", Some(&[changed, AS_ASKED[1]]))?;
    let waits = || -> Outcome<bool> {
        let stops = case.stops()?;
        Ok(stops
            .iter()
            .any(|stop| stop.why.contains("Q-0101 waits for the owner's answer")))
    };
    assert!(waits()?);
    let yes = (
        "Q-0101".parse::<QuestionId>()?,
        Answer::Words("yes".to_owned()),
    );
    case.desk.questions.1.replace(vec![yes]);
    assert!(!waits()?);
    Ok(())
}

/// Breaks: hold the approve of whoever judges the calls back for a point that waits; or let the lead's through.
#[test]
fn a_changed_point_holds_back_no_approve_of_the_calls() -> Outcome {
    let case = Case::of_points_and("held")?;
    case.seats()?;
    case.link("developer", Some(&answers::ANSWERS))?;
    // The call has the first place, so the points have those after it.
    let [first, second] = [2, 3].map(|n| Entry {
        place: Place::One(n),
        ..FIRST
    });
    let changed = Changed {
        proposed: "a count",
        why: "a list is long",
    };
    let built = [
        Entry {
            changed: Some(changed),
            ..first
        },
        Entry {
            shown: Some("src/net.rs:1"),
            ..second
        },
    ];
    case.link("developer", Some(&built))?;
    assert_eq!(case.approve("peer", &answers::HELD)?, "");
    let held = [first, second].map(|entry| Entry {
        held: Some(true),
        ..entry
    });
    let lead = case.approve("team-lead", &held)?;
    assert!(
        lead.contains("Q-0101 waits for the owner's answer"),
        "{lead}"
    );
    Ok(())
}

/// Break: ask the owner about one point before the next is checked, and he answers what no request says.
#[test]
fn no_point_is_put_to_the_owner_while_another_can_not_be() -> Outcome {
    let case = Case::of_points()?;
    let ledger = case.desk.store().root().join("decisions/events.jsonl");
    let lines = fs::read_to_string(&ledger)?;
    let long = "Show the marks. ".repeat(30);
    fs::write(&ledger, lines.replace("Show the marks. Talk too.", &long))?;
    let changed = |entry| Entry {
        changed: Some(Changed {
            proposed: "a count",
            why: "a list is long",
        }),
        ..entry
    };
    let refused = case
        .link("developer", Some(&[changed(FIRST), changed(SECOND)]))
        .expect_err("the words of the second point are too long");
    assert!(
        refused.to_string().contains("too long for one question"),
        "{refused}"
    );
    assert_eq!(case.desk.owner.0.borrow().len(), 0);
    case.link("developer", Some(&[changed(FIRST)]))?;
    assert_eq!(case.desk.owner.0.borrow().len(), 1);
    Ok(())
}

/// Breaks: leave the question about an answer that another replaced on the owner's list without a word, or the one put
/// before the code; tell of the one that stands; or of one that he answered.
#[test]
fn a_new_answer_tells_which_question_still_asks_about_the_old_one() -> Outcome {
    let case = Case::of_points()?;
    let said = PointAnswered {
        row: "Stream".to_owned(),
        answered: "P-0001.1=changed: a page; why: a list is long".parse()?,
        asked: Some("Q-0042".parse()?),
        difference: None,
    };
    case.desk.write_as("local_developer", said)?;
    let left = |entry: Entry| -> Outcome<Vec<String>> {
        let told = case.author_told("developer", Some(&[entry]), false)?;
        Ok(told.left.iter().map(|left| left.0.to_string()).collect())
    };
    let changed = |proposed| Entry {
        changed: Some(Changed {
            proposed,
            why: "a list is long",
        }),
        ..FIRST
    };
    assert_eq!(left(changed("a count"))?, ["Q-0042"]);
    assert_eq!(left(changed("a count"))?, ["Q-0042"]);
    assert_eq!(left(changed("a sum"))?, ["Q-0042", "Q-0101"]);
    let no = ("Q-0042".parse()?, Answer::Words("no".to_owned()));
    case.desk.questions.1.replace(vec![no]);
    assert_eq!(left(AS_ASKED[0])?, ["Q-0101", "Q-0102"]);
    Ok(())
}

/// Break: tell the answer to the asker and the lead alone, and an architect that judges the point goes on waiting.
#[test]
fn an_architect_that_judges_a_changed_point_hears_the_owners_answer() -> Outcome {
    let case = Case::of_points()?;
    let split = PlanSplit {
        rows: vec!["Stream".to_owned()],
        answer: None,
    };
    case.desk.write_as("team-lead", split)?;
    case.answers_as_designed()?;
    let put = case.desk.owner.0.borrow();
    let first = put.first().ok_or("a question to the owner")?;
    assert_eq!(first.told, [Whom::Role("architect".to_owned())]);
    Ok(())
}

/// Breaks: ask the owner again in the review about what the row put to him before its code; or take that question for one
/// about another proposal, or go on with it once it was taken back.
#[test]
fn a_change_put_to_the_owner_before_the_code_is_not_asked_again() -> Outcome {
    let case = Case::of_points()?;
    let said = PointAnswered {
        row: "Stream".to_owned(),
        answered: "P-0001.1=changed: a count; why: a list is long".parse()?,
        asked: Some("Q-0042".parse()?),
        difference: None,
    };
    case.desk.write_as("local_developer", said)?;
    let changes = |proposed| {
        let changed = Entry {
            changed: Some(Changed {
                proposed,
                why: "a list is long",
            }),
            ..FIRST
        };
        case.link("developer", Some(&[changed]))
    };
    let asked = || case.desk.owner.0.borrow().len();
    case.link("developer", Some(&AS_ASKED[1..]))?;
    changes("a count")?;
    assert_eq!(asked(), 0, "he was asked before the code");
    case.seats()?;
    let open = case.approve("team-lead", &HELD)?;
    assert!(open.contains("Q-0042 waits"), "{open}");
    changes("a sum")?;
    assert_eq!(asked(), 1, "another proposal is another question");
    let back = ("Q-0042".parse()?, Answer::TakenBack);
    case.desk.questions.1.replace(vec![back]);
    changes("a count")?;
    assert_eq!(asked(), 2, "a question taken back is asked anew");
    Ok(())
}
