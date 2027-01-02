//! What a row builds otherwise than an order of the owner's says: it rests until they agreed, its taker answers before the word is
//! shown, and no request of it goes in before.

use std::fs;

use co_core::{
    Build,
    ChangeName,
    Config,
    Decision,
    DecisionId,
    DifferenceId,
    FindingId,
    Instead,
    PrJoined,
    PrLinked,
    PrRow,
    PrTagged,
    PullRequestRef,
    SaidPoint,
    ScopePlaces,
    Subject,
};
use co_fixtures::tasks::{
    HEAD,
    URL,
    pull,
};
use co_ledger::{
    Signature,
    decisions::{
        Claim,
        Difference,
        DifferenceState,
        Explained,
        Fits,
        HeldRow,
        Ledger,
        On,
        Place as SentencePlace,
        Placed,
        RowText,
        Second,
        WordGiven,
    },
};
use co_store::{
    Mover,
    log::LogRow as _,
    spec::FeatureName,
    task::Tasks as _,
};

use crate::{
    answers::{
        Case,
        Changed,
        Entry,
        ONE,
    },
    fixture::{
        Outcome,
        Refused as _,
    },
    merge,
    merge_local::{
        SHOP,
        Shop,
    },
    pointed::{
        AS_ASKED,
        FIRST,
        HELD,
    },
};
use co_review::{
    answers::Looked,
    merge::Stop,
    verdict::Judgment,
};

impl Case {
    fn log(&self) -> std::path::PathBuf {
        self.desk.store().root().join("decisions/events.jsonl")
    }

    /// P-0001 owes a word from now on.
    fn owes(&self) -> Outcome {
        let log = fs::read_to_string(self.log())?;
        let owes = log.replacen(
            r#""id": "P-0001""#,
            r#""id": "P-0001", "owes_word": true"#,
            1,
        );
        assert_ne!(owes, log);
        Ok(fs::write(self.log(), owes)?)
    }

    /// A word on P-0001 as `with` makes it of an empty one.
    fn word(&self, with: impl FnOnce(WordGiven) -> WordGiven) -> Outcome {
        let order: DecisionId = "P-0001".parse()?;
        let word = with(WordGiven {
            order,
            places: Vec::new(),
            otherwise: Vec::new(),
            again: Vec::new(),
            same: Vec::new(),
            met: Vec::new(),
            dropped: Vec::new(),
            rows: Vec::new(),
            by: "dry-lead".to_owned(),
            at: "2026-12-01T11:00:00+00:00".parse()?,
        });
        let log = fs::read_to_string(self.log())?;
        Ok(fs::write(self.log(), log + &word.line().line()? + "\n")?)
    }

    fn text_of(&self, row: &str) -> Outcome<RowText> {
        let plan = self.desk.store().plan(&self.desk.task)?;
        let found = plan.every().iter().find(|one| one.id() == row);
        Ok(RowText::of(self.desk.id(), found.ok_or("the row")?))
    }

    /// The marks are shown as a count, P-0001/d1, on each row that builds them.
    fn counts(&self) -> Outcome {
        let feature = FeatureName {
            task: Some(self.desk.id().clone()),
            name: "Marks".to_owned(),
        };
        let count = Difference {
            id: d1()?,
            on: On::Feature(feature),
            instead: Instead {
                proposed: "a count".to_owned(),
                why: "a list is long".to_owned(),
            },
            rows: Vec::new(),
            not_built: false,
            finding: None,
            by: None,
        };
        self.word(|word| WordGiven {
            otherwise: vec![count],
            ..word
        })
    }

    /// A separate reader finds one thing on `row` against P-0001, or gave no answer.
    fn reads(&self, row: &str, claims: Result<(), &str>) -> Outcome {
        let store = self.desk.store();
        let ledger = Ledger::of(store)?;
        let order = ledger.recorded("P-0001".parse()?).ok_or("the order")?;
        let typed = ledger.typed(order, store)?;
        let claim = [Claim {
            sentence: typed.clone(),
            otherwise: "it only counts".to_owned(),
        }];
        let read = ledger.compared(
            HeldRow {
                order,
                typed: &typed,
                row: self.text_of(row)?,
                claims: claims.map(|()| &claim[..]).map_err(str::to_owned),
                at: "2026-12-01T11:00:00+00:00".parse()?,
            },
            &Config::load(&Build::compiled())?.approvals,
        );
        let log = fs::read_to_string(self.log())?;
        Ok(fs::write(self.log(), log + &read.line().line()? + "\n")?)
    }

    /// The owner's word on P-0001/d1 is `state`.
    fn owner_says(&self, state: DifferenceState) -> Outcome {
        let states = [(d1()?, state)].into_iter().collect();
        self.desk.questions.4.replace(states);
        Ok(())
    }

    /// `dev-a` answers `said` for `Oven` once the word was shown: what goes to the owner then.
    fn says_again(&self, said: &str) -> Outcome<String> {
        let said: SaidPoint = said.parse()?;
        let mut co = self.desk.co("dev-a");
        let answers = co.answers_named(self.desk.id(), &["Oven"], &[said])?;
        co.answer_points(self.desk.id(), &["Oven"], &answers)?;
        let put = co.put_points(self.desk.id(), "Oven", &self.desk.owner, true)?;
        Ok(put.to_string())
    }

    fn asked(&self) -> usize {
        self.desk.owner.0.borrow().len()
    }

    /// Why the merge of the request waits.
    fn stopped(&self) -> Outcome<String> {
        let stops = self.stops()?;
        let whys: Vec<String> = stops.into_iter().map(|stop| stop.why).collect();
        Ok(whys.join("\n"))
    }
}

fn d1() -> Outcome<DifferenceId> {
    Ok("P-0001/d1".parse()?)
}

const ANSWERS: [&str; 2] = ["P-0001.1=as asked", "P-0002.1=as asked"];

/// Breaks: offer or give a row before the word on its order is whole, or before the owner agreed to what it does otherwise; or keep it
/// after; or hold one while the settings ask for no word.
#[test]
fn a_row_rests_until_the_word_on_its_order_is_whole() -> Outcome {
    let mut case = Case::of_free_rows()?;
    case.owes()?;
    let offered = case.offered()?;
    assert!(
        offered.iter().any(|row| row == "Oven"),
        "it is switched off"
    );
    case = Case::of_free_rows()?;
    case.desk = case.desk.asking_word();
    let is_offered =
        || -> Outcome<bool> { Ok(case.offered()?.iter().any(|row| row == "Oven")) };
    assert!(is_offered()?, "an order from before the word");
    case.owes()?;
    assert!(!is_offered()?);
    let refused = case.takes("Oven", &ANSWERS)?;
    for part in [
        "rests: a sentence of P-0001 has no place",
        "--otherwise nothing",
    ] {
        assert!(refused.contains(part), "{part}: {refused}");
    }
    let oven = case.text_of("Oven")?;
    case.word(|word| WordGiven {
        places: vec![Placed {
            sentence: "Talk too.".to_owned(),
            place: SentencePlace::Settled,
            left: vec!["Talk too.".to_owned()],
        }],
        rows: vec![oven],
        ..word
    })?;
    assert_eq!(case.rests("Oven")?, None);
    assert!(is_offered()?);

    case.counts()?;
    for (state, says) in [
        (
            DifferenceState::NotAsked,
            "is not asked about P-0001/d1 yet",
        ),
        (DifferenceState::Waits, "P-0001/d1 waits for"),
        (DifferenceState::Refused, "--drop d1"),
    ] {
        case.owner_says(state)?;
        let rests = case.rests("Oven")?.ok_or("it goes on")?;
        assert!(rests.contains(says), "{rests}");
        assert!(!is_offered()?, "{rests}");
    }
    case.owner_says(DifferenceState::Agreed)?;
    assert_eq!(case.rests("Oven")?, None);
    assert!(is_offered()?);
    assert_eq!(case.takes("Oven", &ANSWERS)?, "");

    case.owner_says(DifferenceState::Refused)?;
    let rests = case.rests("Oven")?.ok_or("a row in work goes on")?;
    assert!(rests.contains("--drop d1"), "{rests}");
    Ok(())
}

/// Breaks: show the word before the first answer, or keep still that there is one; ask the owner about a `changed` that may be what they
/// agreed to; ask about one that is; or not ask about another.
#[test]
fn whoever_takes_a_row_answers_before_the_word_is_shown() -> Outcome {
    let mut case = Case::of_free_rows()?;
    case.desk = case.desk.asking_word();
    case.counts()?;
    case.owner_says(DifferenceState::Agreed)?;
    let asked = case.takes("Oven", &[])?;
    assert!(
        asked.contains("A word on P-0001 was given; it comes after your answer."),
        "{asked}"
    );
    assert!(!asked.contains("a count"), "{asked}");

    let other = "P-0001.1=changed: a sum; why: a list is long";
    assert_eq!(case.takes("Oven", &[other, ANSWERS[1]])?, "");
    let put = case.put("Oven")?;
    assert!(put.contains("P-0001.1=agreed d1"), "{put}");
    assert_eq!(case.asked(), 0, "first they read the word");
    assert!(case.rests("Oven")?.is_some());
    let told = case.desk.co("dev-a").word_told(case.desk.id(), ["Oven"])?;
    assert!(told.contains("a count; why: a list is long"), "{told}");

    let wrong = case
        .says_again("P-0001.1=agreed d2")
        .expect_err("none such");
    assert!(
        wrong.to_string().contains("does not stand on this row"),
        "{wrong}"
    );
    assert_eq!(case.says_again("P-0001.1=agreed d1")?, "");
    assert_eq!(case.asked(), 0);
    assert_eq!(
        case.kept("Oven")?[0],
        "P-0001.1=changed: a count; why: a list is long"
    );
    assert_eq!(case.rests("Oven")?, None);

    let put = case.says_again(other)?;
    assert!(
        put.starts_with("Q-0101 asks the owner about P-0001.1"),
        "{put}"
    );
    assert_eq!(case.asked(), 1, "theirs is another");
    Ok(())
}

/// Breaks: let a request be approved or merged while the owner did not agree to what its row does otherwise; ask them again about it in the
/// review; take one that stands for a dropped one where the request is the row's design; or go on with an answer whose difference a
/// word dropped.
#[test]
fn a_request_waits_until_the_owner_agreed_to_each_difference() -> Outcome {
    let built = || -> Outcome<Case> {
        let mut case = Case::of_points()?;
        case.github = merge::github();
        case.push(HEAD, ONE);
        case.desk = case.desk.approved(URL)?.later().asking_word();
        case.counts()?;
        Ok(case)
    };
    let (case, seated) = (built()?, built()?);
    seated.seats()?;
    let count = Entry {
        changed: Some(Changed {
            proposed: "a count",
            why: "a list is long",
        }),
        ..FIRST
    };
    for one in [&case, &seated] {
        one.link("developer", Some(&[count, AS_ASKED[1]]))?;
    }
    assert_eq!(case.asked(), 0, "the difference asks by itself");

    for (state, says) in [
        (DifferenceState::Waits, "P-0001/d1 waits for"),
        (DifferenceState::Refused, "--drop d1"),
    ] {
        case.owner_says(state)?;
        let stopped = case.stopped()?;
        assert!(stopped.contains(says), "{stopped}");
        seated.owner_says(state)?;
        let approve = seated.approve("team-lead", &HELD)?;
        assert!(approve.contains(says), "{approve}");
    }
    let leads = |state| -> Outcome<bool> {
        case.owner_says(state)?;
        let of_d1 = |stop: &Stop| stop.why.contains("P-0001/d1");
        let stop = case.stops()?.into_iter().find(of_d1).ok_or("it goes in")?;
        Ok(stop.mover() == Mover::Lead)
    };
    assert!(leads(DifferenceState::Refused)?, "the author gives no word");
    assert!(!leads(DifferenceState::Waits)?);
    case.owner_says(DifferenceState::Agreed)?;
    let stopped = case.stopped()?;
    assert!(!stopped.contains("P-0001/d1"), "{stopped}");

    let stream = case.text_of("Stream")?;
    let dropped = vec![d1()?];
    case.word(|word| WordGiven {
        rows: vec![stream],
        dropped,
        ..word
    })?;
    case.owner_says(DifferenceState::Refused)?;
    let stopped = case.stopped()?;
    assert!(
        stopped.contains("was dropped: answer the point again"),
        "{stopped}"
    );
    let again = case
        .link("developer", Some(&[count]))
        .expect_err("it was refused");
    assert!(
        again.to_string().contains("does not stand on this row"),
        "{again}"
    );
    let mut case = case;
    case.desk.asks_word(false);
    let stopped = case.stopped()?;
    assert!(
        !stopped.contains("P-0001/d1"),
        "it is switched off: {stopped}"
    );
    case.desk.asks_word(true);
    case.link("developer", Some(&[AS_ASKED[0]]))?;
    let stopped = case.stopped()?;
    assert!(!stopped.contains("P-0001/d1"), "{stopped}");
    Ok(())
}

impl Case {
    /// The plan's `from` reads `to`.
    fn rewrites(&self, from: &str, to: &str) -> Outcome {
        let path = self.desk.path("plan.md");
        let plan = fs::read_to_string(&path)?;
        let new = plan.replacen(from, to, 1);
        assert_ne!(new, plan);
        Ok(fs::write(path, new)?)
    }
}

/// Breaks: take the owner's yes on one feature of an order for a yes on another that the same row builds.
#[test]
fn a_difference_answers_the_points_that_it_is_about_alone() -> Outcome {
    let mut case = Case::of_free_rows()?;
    case.desk = case.desk.asking_word();
    case.rewrites("| Marks | 3 |", "| Marks, Talk | 3 |")?;
    case.counts()?;
    case.owner_says(DifferenceState::Agreed)?;
    let same = "P-0001.2=changed: a count; why: a list is long";
    let points = [ANSWERS[0], same, ANSWERS[1], "P-0002.2=as asked"];
    assert_eq!(case.takes("Oven", &points)?, "");
    let put = case.put("Oven")?;
    assert!(
        put.starts_with("Q-0101 asks the owner about P-0001.2"),
        "{put}"
    );
    assert_eq!(case.asked(), 1);

    let refused = case
        .says_again("P-0001.2=agreed d1")
        .expect_err("it is about the marks");
    assert!(
        refused
            .to_string()
            .contains("P-0001/d1 is not about P-0001.2"),
        "{refused}"
    );
    assert_eq!(case.says_again("P-0001.1=agreed d1")?, "");
    Ok(())
}

/// Breaks: give a member the words of a difference that `word_told` keeps from them.
#[test]
fn a_difference_is_named_by_no_member_who_may_not_read_it() -> Outcome {
    let mut case = Case::of_free_rows()?;
    let other = case.desk.open_task("Keys")?;
    let log = fs::read_to_string(case.log())?;
    let (first, rest) = log.split_once('\n').ok_or("an order")?;
    let of = |task: &str| {
        [
            format!("\"task\": \"{task}\", \"source"),
            format!(".tasks/{task}/"),
        ]
    };
    let [from, to] = [of(&case.desk.task), of(&other)];
    let first = first.replace(&from[0], &to[0]).replace(&from[1], &to[1]);
    assert!(first.contains(&to[1]), "{first}");
    fs::write(case.log(), format!("{first}\n{rest}"))?;
    let at = tempfile::tempdir()?;
    let closed = format!("task = \"\"\nclosed = [\"{other}\"]\n");
    case.desk = case
        .desk
        .with_settings(at.path(), "notes.toml", &closed)?
        .asking_word();
    case.counts()?;
    case.owner_says(DifferenceState::Agreed)?;
    let told = case.desk.co("dev-a").word_told(case.desk.id(), ["Oven"])?;
    assert!(!told.contains("a count"), "{told}");
    let said: SaidPoint = "P-0001.1=agreed d1".parse()?;
    let named = case
        .desk
        .co("dev-a")
        .answers_named(case.desk.id(), &["Oven"], &[said]);
    let why = named.refused();
    assert!(why.contains("stays with those who may read"), "{why}");
    assert!(!why.contains("a count"), "{why}");
    Ok(())
}

/// Breaks: say that nothing differs where nobody spoke of the row; or keep still about a wish that nobody builds.
#[test]
fn the_word_says_nothing_of_a_row_that_nobody_spoke_of() -> Outcome {
    let mut case = Case::of_free_rows()?;
    case.desk = case.desk.asking_word();
    let told = |case: &Case| -> Outcome<String> {
        Ok(case.desk.co("dev-a").word_told(case.desk.id(), ["Oven"])?)
    };
    let wish = Difference {
        id: d1()?,
        on: On::Sentence("Talk too.".to_owned()),
        instead: Instead {
            proposed: "not built".to_owned(),
            why: "nobody talks".to_owned(),
        },
        rows: Vec::new(),
        not_built: true,
        finding: None,
        by: None,
    };
    case.word(|word| WordGiven {
        otherwise: vec![wish],
        ..word
    })?;
    case.owner_says(DifferenceState::Waits)?;
    let said = told(&case)?;
    assert!(said.contains("it says nothing of this row"), "{said}");
    assert!(said.contains("No row builds these of it:"), "{said}");
    assert!(said.contains("nobody talks"), "{said}");
    let oven = case.text_of("Oven")?;
    case.word(|word| WordGiven {
        rows: vec![oven],
        ..word
    })?;
    let said = told(&case)?;
    assert!(said.contains("nothing will be otherwise"), "{said}");
    assert!(said.contains("nobody talks"), "{said}");
    Ok(())
}

/// Break: let a member take a row without its word because it waits for their own row too.
#[test]
fn a_row_behind_its_taker_s_own_rests_for_the_word_too() -> Outcome {
    let mut case = Case::of_free_rows()?;
    case.desk = case.desk.asking_word();
    let plan = "| task | owner | files | after | feature | points | state |\n|---|---|---|---|---|---|---|\n\
                | Alone: it stands alone [no build] | free (developer) | c.rs | | none | 3 | open |\n\
                | Oven: it bakes [no build] | free (developer) | c.rs | Alone | Marks | 3 | open |\n";
    fs::write(case.desk.path("plan.md"), plan)?;
    assert_eq!(case.takes("Alone", &[])?, "");
    case.owes()?;
    let refused = case.takes("Oven", &ANSWERS)?;
    assert!(
        refused.contains("rests: a sentence of P-0001 has no place"),
        "{refused}"
    );
    Ok(())
}

/// Break: look at the rows of the task alone that links the request.
#[test]
fn a_request_waits_for_a_difference_on_a_row_that_another_task_joined() -> Outcome {
    let mut case = Case::of_points()?;
    case.github = merge::github();
    case.push(HEAD, ONE);
    case.desk = case.desk.approved(URL)?.later().asking_word();
    case.rewrites("| acme/app | Marks | open |", "| acme/app | none | open |")?;
    case.counts()?;
    case.owner_says(DifferenceState::Waits)?;
    let stopped = case.stopped()?;
    assert!(!stopped.contains("P-0001/d1"), "{stopped}");

    let other = case.desk.open_task("The roof")?;
    let plan = format!(
        "| task | owner | files | feature | state |\n|---|---|---|---|---|\n\
         | Roof: it holds [no build] | dry-peer | acme/app | {}/Marks | open |\n",
        case.desk.task
    );
    let store = case.desk.store().root().to_owned();
    fs::write(store.join(&other).join("plan.md"), plan)?;
    let joined = PrJoined {
        url: pull(URL).into(),
        rows: vec!["Roof".to_owned()],
    };
    case.desk.write_to(&other, "peer", joined)?;
    let stopped = case.stopped()?;
    assert!(stopped.contains("P-0001/d1 waits for"), "{stopped}");
    Ok(())
}

/// Break: ask about the differences of pull requests alone.
#[test]
fn a_change_without_a_request_waits_for_the_owner_s_yes_too() -> Outcome {
    let case = Case::of_points()?;
    case.counts()?;
    case.owner_says(DifferenceState::Waits)?;
    let Case { desk, github, .. } = case;
    let shop = Shop::over(desk.asking_word(), SHOP)?;
    let change = shop.opens()?;
    let row = PrRow {
        url: ChangeName::from(change).into(),
        row: "Stream".to_owned(),
        beside: Vec::new(),
    };
    shop.desk.write_as("developer", row)?;
    shop.approves(change)?;
    let why = shop.clears("team-lead", change).refused();
    assert!(why.contains("P-0001/d1 waits for"), "{why}");
    let head = shop.head().parse()?;
    let judgment = Judgment {
        task_id: &shop.desk.task,
        subject: &Subject::Change(change),
        decision: Some(Decision::Approve),
        sha: Some(&head),
        checks: &[],
        note: "",
        on_behalf: None,
        name: "",
        text: None,
        live: None,
        typed: None,
        words: &[],
        judged: &[],
        kept: &[],
        answers: &[],
        clone: None,
        taken: None,
        rounds: &[],
        reading: &[],
        tasks: None,
    };
    let weighs = || -> Outcome<String> {
        let weighed = shop
            .desk
            .co("peer")
            .weigh(&github, &judgment, Looked::default)?;
        Ok(weighed
            .refused
            .map(|why| why.to_string())
            .unwrap_or_default())
    };
    let why = weighs()?;
    assert!(why.contains("P-0001/d1 waits for"), "{why}");

    let agreed = [(d1()?, DifferenceState::Agreed)].into_iter().collect();
    shop.desk.questions.4.replace(agreed);
    assert_eq!(weighs()?, "");
    shop.clears("team-lead", change)?;
    Ok(())
}

impl Case {
    /// The older decision P-0003 is said to settle the count, for `level` in the log's form.
    fn counts_by_older(&self, level: &str) -> Outcome {
        self.counts()?;
        let log = fs::read_to_string(self.log())?;
        let older = format!(
            "{{\"v\":1,\"kind\":\"added\",\"id\":\"P-0003\",\"at\":\"2026-11-01T10:00:00+00:00\",\"said\":\"2026-11-01\",\
             \"words\":\"A count will do.\",\"settles\":\"counts\",\"task\":\"\",\"source\":\".tasks/{}/intake.md:1\",\"supersedes\":\"\",\
             \"reach\":{{\"level\":{level},\"ends\":\"replaced\"}}}}\n",
            self.desk.id()
        );
        let (held, count) = log.trim_end().rsplit_once('\n').ok_or("the word")?;
        let by = "\"by\": {\"decision\": \"P-0003\",\"words\":\"A count will do\",\"fits\":\"the same marks\"}";
        let first = "\"otherwise\": [{";
        let by_older = count.replacen(first, &format!("{first}{by},"), 1);
        assert_ne!(by_older, count);
        Ok(fs::write(
            self.log(),
            format!("{held}\n{older}{by_older}\n"),
        )?)
    }

    /// A second person says that P-0003 fits.
    fn confirmed(&self) -> Outcome {
        let fits = Fits {
            difference: d1()?,
            decision: "P-0003".parse()?,
            doubt: None,
            by: "dry-manager".to_owned(),
            at: "2026-12-01T12:00:00+00:00".parse()?,
        };
        let log = fs::read_to_string(self.log())?;
        Ok(fs::write(self.log(), log + &fits.line().line()? + "\n")?)
    }
}

/// Breaks: let a request in before the second person spoke, or keep one that an older decision settles; call the lead for the second
/// person's answer; let a request of another repository in by it; or judge the row without the repository of its request, or by that of its design, so that
/// nothing asks the owner about what keeps the request.
#[test]
fn a_request_goes_in_by_an_older_decision_that_covers_its_repository() -> Outcome {
    let built = |level: &str| -> Outcome<Case> {
        let mut case = Case::of_points()?;
        case.github = merge::github();
        case.push(HEAD, ONE);
        case.desk = case.desk.approved(URL)?.later().asking_word();
        case.counts_by_older(level)?;
        case.link("developer", Some(&AS_ASKED))?;
        Ok(case)
    };
    let case = built("\"company\"")?;
    let of_d1 = |case: &Case| -> Outcome<Option<Stop>> {
        let mut stops = case.stops()?.into_iter();
        Ok(stops.find(|stop| stop.why.contains("P-0001/d1")))
    };
    let waits = of_d1(&case)?.ok_or("it goes in")?;
    assert!(
        waits.why.contains("waits for a second person"),
        "{}",
        waits.why
    );
    assert!(waits.mover() != Mover::Lead, "somebody else answers");
    case.confirmed()?;
    assert!(of_d1(&case)?.is_none(), "it is settled");
    assert_eq!(case.asked(), 0, "the owner is not asked again");

    let elsewhere = built("{\"repository\":\"ada/other\"}")?;
    elsewhere.confirmed()?;
    let waits = of_d1(&elsewhere)?.ok_or("it goes in")?;
    assert!(
        waits.why.contains("does not settle P-0001/d1 here"),
        "{}",
        waits.why
    );
    assert!(waits.mover() == Mover::Lead);

    let here = format!("{{\"repository\":\"{}\"}}", pull(URL).repo);
    let beside = built(&here)?;
    beside.confirmed()?;
    assert!(of_d1(&beside)?.is_none(), "it covers the request");
    let links = |url: &str| -> Outcome {
        let other: PullRequestRef = url.parse()?;
        let linked = PrLinked {
            url: other.clone().into(),
            author: String::new(),
        };
        let of_row = PrRow {
            url: other.into(),
            row: "Stream".to_owned(),
            beside: Vec::new(),
        };
        beside.desk.write_as("local_developer", linked)?;
        beside.desk.write_as("local_developer", of_row)?;
        Ok(())
    };
    let design = "https://github.com/ada/other/pull/2";
    links(design)?;
    let tagged = PrTagged {
        url: design.parse::<PullRequestRef>()?.into(),
        importance: "design:architect".to_owned(),
        groups: vec![vec!["architect".to_owned()]],
        holds: ScopePlaces::default(),
        without: Vec::new(),
    };
    beside.desk.write_as("local_team-lead", tagged)?;
    assert_eq!(beside.rests("Stream")?, None, "a design holds no work");
    links("https://github.com/ada/other/pull/3")?;
    let rests = beside.rests("Stream")?.ok_or("the row goes on")?;
    assert!(rests.contains("does not settle P-0001/d1 here"), "{rests}");
    Ok(())
}

/// Breaks: leave out what a separate reader found of the row, or that nobody read it, where the taker has answered.
#[test]
fn the_word_tells_what_a_separate_reader_found() -> Outcome {
    let mut case = Case::of_free_rows()?;
    case.desk = case.desk.asking_word();
    let told = |case: &Case| -> Outcome<String> {
        Ok(case.desk.co("dev-a").word_told(case.desk.id(), ["Oven"])?)
    };
    assert_eq!(told(&case)?, "");
    case.reads("Oven", Err("no answer in 60 s"))?;
    let none = told(&case)?;
    assert!(none.contains("No separate reader held "), "{none}");
    case.reads("Oven", Ok(()))?;
    let found = told(&case)?;
    assert!(
        found.contains("P-0001/f1") && found.contains("it only counts"),
        "{found}"
    );
    Ok(())
}

/// Breaks: let a request in, or its approve, past what a reader found on a row in work; or hold it once a second person confirms that
/// it is no difference.
#[test]
fn a_request_waits_while_a_finding_has_no_answer() -> Outcome {
    let built = || -> Outcome<Case> {
        let mut case = Case::of_points()?;
        case.github = merge::github();
        case.push(HEAD, ONE);
        case.desk = case.desk.approved(URL)?.later().asking_word();
        case.owes()?;
        case.link("developer", Some(&AS_ASKED))?;
        Ok(case)
    };
    let (case, seated) = (built()?, built()?);
    seated.seats()?;
    let finding: FindingId = "P-0001/f1".parse()?;
    for one in [&case, &seated] {
        one.reads("Stream", Ok(()))?;
    }
    let stopped = case.stopped()?;
    assert!(stopped.contains("the reader found P-0001/f1"), "{stopped}");
    let approve = seated.approve("team-lead", &HELD)?;
    assert!(approve.contains("P-0001/f1"), "{approve}");

    case.word(|word| WordGiven {
        same: vec![Explained {
            finding,
            why: "a count shows them".to_owned(),
        }],
        ..word
    })?;
    let of_f1 = |stop: &Stop| stop.why.contains("P-0001/f1");
    let stop = case.stops()?.into_iter().find(of_f1).ok_or("it goes in")?;
    assert_ne!(stop.mover(), Mover::Lead, "the lead gave their word");
    let second = Second {
        finding,
        doubt: None,
        signature: Signature {
            by: "ada",
            at: "2026-12-01T12:00:00+00:00".parse()?,
        },
    };
    let approvals = Config::load(&Build::compiled())?.approvals;
    let lines = Ledger::of(case.desk.store())?.second(second, &approvals)?;
    let log = fs::read_to_string(case.log())?;
    fs::write(case.log(), log + &lines[0].line()? + "\n")?;
    let stopped = case.stopped()?;
    assert!(!stopped.contains("P-0001/f1"), "{stopped}");
    Ok(())
}
