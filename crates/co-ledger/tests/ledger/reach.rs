//! For whom a decision holds and what ends it: the pairs that fit, whether one holds against the plan, the task's
//! state and the day, what a later row says of an old one, and the lists and the page made of them.

use std::{
    error::Error,
    fs::{
        self,
        Permissions,
    },
    os::unix::fs::PermissionsExt as _,
};

use co_core::{
    Approvals,
    Body,
    Build,
    Config,
    Refusal,
    company::OWNER,
};
use co_fixtures::{
    logs::Warnings,
    tasks::{
        AT,
        REPO,
        TaskFolder,
        repositories,
        session,
        step,
    },
};
use co_ledger::{
    Day,
    Projects,
    Signature,
    decisions::{
        CheckError,
        Decision,
        Draft,
        Ends,
        Held,
        Hold,
        Judged,
        Ledger,
        Level,
        Moment,
        Over,
        OwnRows,
        Reach,
        ReachError,
        Since,
        Sorting,
        Wanted,
    },
};
use co_store::{
    Plan,
    log::LogRow as _,
    spec::FeatureName,
    store::{
        CURRENT,
        ReadStore,
    },
    task::{
        Step,
        Task,
    },
};

type Outcome = Result<(), Box<dyn Error>>;

/// The member every row here is written by.
const BY: &str = "lead-1";
/// A plan with one open row, one done and one dropped.
const PLAN: &str = "| row | owner | state |\n|---|---|---|\n\
    | **A.** the page | dev-1 | open |\n| **B.** the log | dev-2 | done |\n| **C.** the board | dev-3 | dropped |\n";

/// A task with a plan, and the decisions log a test writes.
struct Office {
    folder: TaskFolder,
    task: Task,
    approvals: Approvals,
    projects: Projects,
    log: String,
}

impl Office {
    fn open() -> Result<Office, Box<dyn Error>> {
        let folder = TaskFolder::open();
        let task = folder.create("Record decisions", &session("local_manager"));
        let build = Build::compiled();
        let office = Office {
            approvals: Config::load(&build)?.approvals,
            projects: Projects::of(&build)?,
            log: String::new(),
            folder,
            task,
        };
        office.plan(PLAN)?;
        Ok(office)
    }

    fn plan(&self, text: &str) -> Outcome {
        Ok(fs::write(
            self.folder.root().join(&self.task.id).join("plan.md"),
            text,
        )?)
    }

    fn close(&self) -> Result<Task, Box<dyn Error>> {
        let done: Body = step(Step::Done, "finished: shipped");
        Ok(self
            .folder
            .append(&self.task.id, &session("local_manager"), done, None)?)
    }

    fn ledger(&self) -> Result<Ledger, Box<dyn Error>> {
        Ok(self.log.parse()?)
    }

    fn write(&mut self, line: &str) {
        self.log.push_str(line);
        self.log.push('\n');
    }

    /// The decision recorded in the task that settles `settles` in the words `words`.
    fn add(
        &mut self,
        settles: &str,
        words: &str,
        reach: Option<Reach>,
    ) -> Result<Decision, Box<dyn Error>> {
        self.replace(settles, words, reach, None)
    }

    fn replace(
        &mut self,
        settles: &str,
        words: &str,
        reach: Option<Reach>,
        old: Option<&Decision>,
    ) -> Result<Decision, Box<dyn Error>> {
        let draft = Draft {
            said: "2026-12-17".parse()?,
            words: words.to_owned(),
            settles: settles.to_owned(),
            task: Some(self.task.id.clone()),
            source: "chat:1".parse()?,
            supersedes: old.map(|old| old.id),
            owes_word: false,
            reach,
            word: None,
            message: None,
            question: None,
            keeps: None,
            wanted: None,
        };
        let checked = draft.checked(&self.approvals, self.folder.store())?;
        let (decision, line) = self.ledger()?.add(checked, AT.parse()?)?;
        self.write(&line.line()?);
        Ok(decision)
    }

    fn sort(
        &mut self,
        decision: &Decision,
        reach: Reach,
        settles: Option<&str>,
    ) -> Outcome {
        let settles = settles.map(str::to_owned);
        let line = self.ledger()?.sort(
            decision.id,
            Sorting { reach, settles },
            Signature {
                by: BY,
                at: AT.parse()?,
            },
            &self.approvals,
        )?;
        self.write(&line.line()?);
        Ok(())
    }

    fn end(&mut self, decision: &Decision, why: &str) -> Outcome {
        let line = self.ledger()?.end(
            decision.id,
            why,
            Signature {
                by: BY,
                at: AT.parse()?,
            },
            &self.approvals,
        )?;
        self.write(&line.line()?);
        Ok(())
    }

    /// Whether `decision` holds on `day`.
    fn hold(&self, decision: &Decision, day: &str) -> Result<Hold, Box<dyn Error>> {
        let ledger = self.ledger()?;
        let decision = ledger.recorded(decision.id).ok_or("no such decision")?;
        Ok(ledger.hold(decision, &Moment::at(self.folder.store(), day.parse()?)))
    }

    /// Whether `decision` is to be judged on `day`.
    fn is_due(&self, decision: &Decision, day: &str) -> Result<bool, Box<dyn Error>> {
        let ledger = self.ledger()?;
        let decision = ledger.recorded(decision.id).ok_or("no such decision")?;
        let moment = Moment::at(self.folder.store(), day.parse()?);
        Ok(!ledger.to_judge([decision], &moment)?.is_empty())
    }

    /// Says that `decision` asks for `wanted`.
    fn want(&mut self, decision: &Decision, wanted: Wanted) -> Outcome {
        let signature = Signature {
            by: BY,
            at: AT.parse()?,
        };
        let ledger = self.ledger()?;
        let (_, line) = ledger.want(decision.id, (wanted, &[]), "w", signature)?;
        self.write(&line.line()?);
        Ok(())
    }

    /// The features `names` of the task, as a decision asks for them.
    fn features(&self, names: &[&str]) -> Wanted {
        let name = |name: &&str| FeatureName::from(format!("{}/{name}", self.task.id));
        Wanted::Features(names.iter().map(name).collect())
    }

    /// Whether each feature of `decision` was built, where it is to be judged.
    fn built(&self, decision: &Decision) -> Result<Option<Vec<bool>>, Box<dyn Error>> {
        let ledger = self.ledger()?;
        let decision = ledger.recorded(decision.id).ok_or("no such decision")?;
        let moment = Moment::at(self.folder.store(), TODAY.parse()?);
        let due = ledger.to_judge([decision], &moment)?.pop();
        Ok(due.map(|due| due.features.iter().map(|one| one.built).collect()))
    }

    /// Writes down that nobody can use `decision` again.
    fn judge(&mut self, decision: &Decision) -> Outcome {
        let signature = Signature {
            by: "judge",
            at: AT.parse()?,
        };
        let line = self.ledger()?.judge(
            decision.id,
            Judged {
                note: None,
                why: "built: it stands",
            },
            signature,
            &self.approvals,
        )?;
        self.write(&line.line()?);
        Ok(())
    }

    /// The open rows `name` owns in the task's plan.
    fn own(&self, name: &str) -> Result<OwnRows, Box<dyn Error>> {
        let mut own = OwnRows::default();
        let plan = Plan::from(self.folder.file(&self.task.id, "plan.md").as_str());
        own.add(&self.task.id.parse()?, &plan.rows(), name);
        Ok(own)
    }

    /// What each decision settles that the owner of `rows` was not shown by `since`, the log's lines and the rows then.
    fn unseen(
        &self,
        rows: &OwnRows,
        since: Option<(u64, &OwnRows)>,
    ) -> Result<Vec<String>, Box<dyn Error>> {
        let ledger = self.ledger()?;
        let since = since.map(|(up_to, rows)| Since { up_to, rows });
        let held = ledger.unseen(
            rows,
            since,
            &Moment::at(self.folder.store(), TODAY.parse()?),
        );
        Ok(held
            .into_iter()
            .map(|held| held.decision.settles.clone())
            .collect())
    }

    fn rows(&self, rows: &[&str]) -> Result<Level, Box<dyn Error>> {
        Ok(Level::Task {
            task: self.task.id.parse()?,
            rows: rows
                .iter()
                .map(|row| row.parse())
                .collect::<Result<_, _>>()?,
        })
    }

    fn reach(&self, rows: &[&str], ends: Ends) -> Result<Reach, Box<dyn Error>> {
        Ok(Reach::of(self.rows(rows)?, ends)?)
    }
}

/// Breaks: wait for the end of one that has none; judge one for a task, or one with a last day, while it holds; or judge one
/// that was replaced, by its successor or by a word that names others, or that nobody sorted.
#[test]
fn a_decision_is_judged_once_it_is_done() -> Outcome {
    let mut office = Office::open()?;
    let company = |ends| Reach::of(Level::Company, ends);
    let wide = office.add("wide", "w", Some(company(Ends::Replaced)?))?;
    let act = office.add("act", "w", Some(company(Ends::Used)?))?;
    let last = Ends::On("2026-12-22".parse()?);
    let dated = office.add("dated", "w", Some(company(last)?))?;
    let open = office.add("open", "w", Some(office.reach(&["A"], Ends::Rows)?))?;
    let built = office.add("built", "w", Some(office.reach(&["B"], Ends::Rows)?))?;
    let whole = office.add("whole", "w", Some(office.reach(&[], Ends::Task)?))?;
    let unsorted = office.add("unsorted", "w", None)?;
    let due = |office: &Office, day: &str| {
        [&wide, &act, &dated, &open, &built, &whole, &unsorted]
            .map(|one| office.is_due(one, day).expect("the ledger"))
    };
    assert_eq!(
        due(&office, TODAY),
        [true, true, false, false, true, false, false]
    );
    assert!(office.is_due(&dated, "2026-12-23")?, "its last day is past");
    office.close()?;
    assert_eq!(
        due(&office, TODAY),
        [true, true, false, true, true, true, false]
    );
    let newer = Some(company(Ends::Replaced)?);
    office.replace("newer", "w", newer, Some(&wide))?;
    assert!(!office.is_due(&wide, TODAY)?, "the newer one is judged");
    let withdrawn = office.add("gone", "w", Some(company(Ends::Replaced)?))?;
    office.end(&withdrawn, "it fell away")?;
    assert!(
        !office.is_due(&withdrawn, TODAY)?,
        "it held on until it fell away"
    );
    let signature = Signature {
        by: BY,
        at: AT.parse()?,
    };
    let (old, news) = (act.id, [dated.id]);
    let line = office
        .ledger()?
        .end_replaced(old, &news, signature, &office.approvals)?;
    office.write(&line.line()?);
    assert!(!office.is_due(&act, TODAY)?, "another took its place");
    Ok(())
}

/// Breaks: judge twice; or keep the word on a decision that was sorted anew since.
#[test]
fn a_judgement_counts_until_the_decision_is_sorted_anew() -> Outcome {
    let mut office = Office::open()?;
    let endless = || Reach::of(Level::Company, Ends::Replaced);
    let one = office.add("one", "w", Some(endless()?))?;
    office.judge(&one)?;
    assert!(!office.is_due(&one, TODAY)?);
    office.sort(&one, endless()?, Some("one, said better"))?;
    assert!(office.is_due(&one, TODAY)?);
    office.judge(&one)?;
    assert!(!office.is_due(&one, TODAY)?);
    Ok(())
}

/// Breaks: judge a decision while a row still builds what it asks for, or before anybody planned that; wait on for a feature
/// whose row was dropped, or that its closed task left; or call one built that was not.
#[test]
fn a_decision_is_judged_once_each_feature_it_asks_for_has_ended() -> Outcome {
    let mut office = Office::open()?;
    let own = office.folder.root().join(&office.task.id);
    fs::write(
        own.join("spec.md"),
        "| name | feature | state |\n|---|---|---|\n| Talk | It talks. | |\n| Files | It opens files. | |\n\
         | Board | It has a board. | |\n| Old | It has a name. | done |\n| New | It sings. | |\n",
    )?;
    office.plan(
        "| row | owner | feature | state |\n|---|---|---|---|\n| **A.** the page | dev-1 | Talk | open |\n\
         | **B.** the log | dev-2 | Files | done |\n| **C.** the board | dev-3 | Board | dropped |\n",
    )?;
    let endless = || Reach::of(Level::Company, Ends::Replaced);
    let mut asking = |names: &[&str]| -> Result<Decision, Box<dyn Error>> {
        let one = office.add("one", "w", Some(endless()?))?;
        office.want(&one, office.features(names))?;
        Ok(one)
    };
    let (open, unplanned) = (asking(&["Files", "Talk"])?, asking(&["Files", "New"])?);
    let (built, dropped) = (asking(&["Files", "Old"])?, asking(&["Board", "Files"])?);
    let gone = asking(&["Gone"])?;
    assert_eq!(office.built(&open)?, None);
    assert_eq!(office.built(&unplanned)?, None);
    assert_eq!(office.built(&built)?, Some(vec![true, true]));
    assert_eq!(office.built(&dropped)?, Some(vec![false, true]));
    assert_eq!(office.built(&gone)?, Some(vec![false]), "no line says it");
    office.close()?;
    assert_eq!(office.built(&open)?, Some(vec![true, false]));
    assert_eq!(office.built(&unplanned)?, Some(vec![true, false]));
    Ok(())
}

/// Breaks: keep the word on a decision whose features were named since; or judge it again for a feature it had named before, or
/// for a word that it asks for nothing.
#[test]
fn a_feature_named_after_a_judgement_brings_a_new_one() -> Outcome {
    let mut office = Office::open()?;
    let endless = Reach::of(Level::Company, Ends::Replaced)?;
    let one = office.add("one", "w", Some(endless))?;
    office.judge(&one)?;
    office.want(&one, office.features(&["Talk"]))?;
    assert!(office.is_due(&one, TODAY)?);
    office.judge(&one)?;
    for wanted in [Wanted::Nothing, office.features(&["Talk"])] {
        office.want(&one, wanted)?;
        assert!(!office.is_due(&one, TODAY)?);
    }
    office.want(&one, office.features(&["Talk", "Files"]))?;
    assert!(office.is_due(&one, TODAY)?);
    Ok(())
}

/// The day every other check is made on.
const TODAY: &str = "2026-12-22";

/// Break: let `Ends::Rows` through for the whole task, and a decision with no rows is over at once.
#[test]
fn a_level_takes_only_the_ends_that_fit_it() -> Outcome {
    let office = Office::open()?;
    let (row, whole) = (office.rows(&["A"])?, office.rows(&[])?);
    let wider: [Level; 3] = [REPO.parse()?, "project:core".parse()?, "company".parse()?];
    let when = || Ends::When("the audit is back".to_owned());
    let on: Ends = "2026-12-31".parse()?;
    for level in [&row, &whole].into_iter().chain(&wider) {
        for ends in [Ends::Used, on.clone(), when()] {
            assert!(Reach::of(level.clone(), ends).is_ok());
        }
        let blank = Reach::of(level.clone(), Ends::When(" ".to_owned()));
        assert_eq!(blank, Err(ReachError::NoEvent));
    }
    let broken = Reach::of(row.clone(), Ends::When("the audit\n  is back ".to_owned()))?;
    assert_eq!(broken.ends(), &when(), "a list prints it on one line");
    assert!(Reach::of(row.clone(), Ends::Rows).is_ok());
    assert_eq!(
        Reach::of(whole.clone(), Ends::Rows),
        Err(ReachError::NoRows)
    );
    for level in [row, whole] {
        assert!(Reach::of(level.clone(), Ends::Task).is_ok());
        assert_eq!(Reach::of(level, Ends::Replaced), Err(ReachError::Endless));
    }
    for level in wider {
        assert!(Reach::of(level.clone(), Ends::Replaced).is_ok());
        assert_eq!(
            Reach::of(level.clone(), Ends::Rows),
            Err(ReachError::NoTask)
        );
        assert_eq!(Reach::of(level, Ends::Task), Err(ReachError::NoTask));
    }
    Ok(())
}

/// Break: derive `Deserialize` past `Reach::of`, and a line by another hand brings in a pair no command writes.
#[test]
fn the_log_refuses_a_pair_that_does_not_fit() -> Outcome {
    let mut office = Office::open()?;
    let company = Reach::of(Level::Company, Ends::Replaced)?;
    office.add("tests run in the lane", "in the lane", Some(company))?;
    assert!(office.ledger().is_ok());
    let wrong = office
        .log
        .replace(r#""ends": "replaced""#, r#""ends": "rows""#);
    assert_ne!(wrong, office.log);
    assert!(wrong.parse::<Ledger>().is_err());
    Ok(())
}

/// Break: read a line with no reach as one for its task, and a thousand old ones hold that nobody looked at.
#[test]
fn a_decision_without_a_reach_is_unsorted_and_never_holds() -> Outcome {
    let mut office = Office::open()?;
    let old = office.add("which key goes first", "the first", None)?;
    assert!(!office.log.contains("reach"));
    assert_eq!(office.hold(&old, TODAY)?, Hold::Unsorted);
    let ledger = office.ledger()?;
    let moment = Moment::at(office.folder.store(), TODAY.parse()?);
    let holding = ledger.holding(&office.task, &office.projects, &moment);
    assert_eq!(
        (holding.own.len(), holding.over.len(), holding.unsorted),
        (0, 0, 1)
    );
    Ok(())
}

/// Break: ask `any` row to be closed where `all` are asked, or let a row the plan lost count as closed.
#[test]
fn a_decision_for_rows_holds_until_each_is_closed_or_the_task_is() -> Outcome {
    let mut office = Office::open()?;
    let both = office.add("s", "w", Some(office.reach(&["A", "B"], Ends::Rows)?))?;
    let closed = office.add("s", "w", Some(office.reach(&["B", "C"], Ends::Rows)?))?;
    assert_eq!(office.hold(&both, TODAY)?, Hold::Holds);
    assert_eq!(office.hold(&closed, TODAY)?, Hold::Over(Over::Rows));
    office.plan(&PLAN.replace("| **A.** the page | dev-1 | open |\n", ""))?;
    assert_eq!(
        office.hold(&both, TODAY)?,
        Hold::Holds,
        "a row that is gone ends nothing"
    );
    office.plan(&PLAN.replace("| open |", "| done |"))?;
    assert_eq!(office.hold(&both, TODAY)?, Hold::Over(Over::Rows));
    office.plan(PLAN)?;
    office.close()?;
    assert_eq!(office.hold(&both, TODAY)?, Hold::Over(Over::Task));
    Ok(())
}

/// Break: ask a task's decision for its day or its event alone, and `co recall` shows it as holding for good.
#[test]
fn a_task_s_decision_is_over_with_its_task_whatever_else_ends_it() -> Outcome {
    let mut office = Office::open()?;
    let day = office.reach(&[], Ends::On("2026-12-31".parse()?))?;
    let event = office.reach(&["A"], Ends::When("the audit is back".to_owned()))?;
    let decisions = [
        office.add("s", "w", Some(day))?,
        office.add("s", "w", Some(event))?,
    ];
    for decision in &decisions {
        assert_eq!(office.hold(decision, TODAY)?, Hold::Holds);
    }
    office.close()?;
    for decision in &decisions {
        assert_eq!(office.hold(decision, TODAY)?, Hold::Over(Over::Task));
    }
    Ok(())
}

/// Break: give the task's error up, and one broken log stops every list.
#[test]
fn a_task_that_cannot_be_read_ends_nothing() -> Outcome {
    let mut office = Office::open()?;
    let row = office.add("s", "w", Some(office.reach(&["B"], Ends::Rows)?))?;
    fs::write(
        office.folder.root().join(&office.task.id).join(CURRENT),
        "no event\n",
    )?;
    let (hold, log) = Warnings::during(|| office.hold(&row, TODAY));
    assert_eq!(hold?, Hold::Holds);
    assert!(
        log.contains(&office.task.id) && log.contains("hold on"),
        "{log}"
    );
    Ok(())
}

/// Break: load a task whose state the caller keeps, or its plan for a decision that no row ends.
#[test]
fn a_moment_that_knows_the_tasks_opens_no_log_of_theirs() -> Outcome {
    let mut office = Office::open()?;
    let task = office.add("s", "w", Some(office.reach(&[], Ends::Task)?))?;
    let rows = office.add("s", "w", Some(office.reach(&["B", "C"], Ends::Rows)?))?;
    let ledger = office.ledger()?;
    let own = office.folder.root().join(&office.task.id);
    let hold_in =
        |store: &ReadStore, decision: &Decision, open| -> Result<Hold, Box<dyn Error>> {
            let known = [(office.task.id.clone(), open)];
            let moment = Moment::at(store, TODAY.parse()?).knowing(known);
            Ok(ledger.hold(
                ledger.recorded(decision.id).ok_or("no such decision")?,
                &moment,
            ))
        };
    let hold = |decision: &Decision, open| hold_in(office.folder.store(), decision, open);
    let (held, log) = Warnings::during(|| -> Outcome {
        fs::write(own.join(CURRENT), "no event\n")?;
        assert_eq!(hold(&task, true)?, Hold::Holds);
        assert_eq!(hold(&task, false)?, Hold::Over(Over::Task));
        assert_eq!(hold(&rows, true)?, Hold::Over(Over::Rows));
        fs::set_permissions(own.join("plan.md"), Permissions::from_mode(0o000))?;
        assert_eq!(hold(&task, true)?, Hold::Holds);
        Ok(())
    });
    held?;
    assert_eq!(log, "", "neither the log nor the plan was asked for");
    // The store above keeps the plan that it read, whose file did not change; this one never read it.
    let anew = ReadStore::folder(office.folder.root());
    let (held, log) = Warnings::during(|| hold_in(&anew, &rows, true));
    assert_eq!(
        held?,
        Hold::Holds,
        "a plan that cannot be read ends nothing"
    );
    assert!(log.contains("the plan cannot be read"), "{log}");
    Ok(())
}

/// Break: end a task's decision with its rows; compare the last day with `<=`; or take one that is only done for overturned.
#[test]
fn the_task_the_day_and_the_one_act_end_a_decision() -> Outcome {
    let mut office = Office::open()?;
    let task = office.add("s", "w", Some(office.reach(&[], Ends::Task)?))?;
    let last: Day = "2026-12-31".parse()?;
    let day = office.add("s", "w", Some(Reach::of(Level::Company, Ends::On(last))?))?;
    let used = office.add("s", "w", Some(Reach::of(Level::Company, Ends::Used)?))?;
    assert_eq!(office.hold(&task, TODAY)?, Hold::Holds);
    office.close()?;
    assert_eq!(office.hold(&task, TODAY)?, Hold::Over(Over::Task));
    assert_eq!(office.hold(&day, "2026-12-31")?, Hold::Holds);
    assert_eq!(
        office.hold(&day, "2027-01-01")?,
        Hold::Over(Over::Past(last))
    );
    assert_eq!(office.hold(&used, TODAY)?, Hold::Over(Over::Used));
    for done in [Over::Used, Over::Rows, Over::Task] {
        assert!(!done.is_overturned(), "{done}");
    }
    assert!(Over::Past(last).is_overturned());
    Ok(())
}

/// Break: drop `ended` from the fold, or ask the reach before the replacement.
#[test]
fn an_event_ends_by_hand_and_a_replacement_ends_anything() -> Outcome {
    let mut office = Office::open()?;
    let audit = Ends::When("the audit is back".to_owned());
    let event = office.add(
        "no merge",
        "wait for the audit",
        Some(Reach::of(Level::Company, audit)?),
    )?;
    assert_eq!(office.hold(&event, TODAY)?, Hold::Holds);
    office.end(&event, "the audit came back clean")?;
    let over = Hold::Over(Over::Ended("the audit came back clean".to_owned()));
    assert_eq!(office.hold(&event, TODAY)?, over);
    assert!(office.end(&event, "again").is_err(), "it is over already");

    let forever = Reach::of(Level::Company, Ends::Replaced)?;
    let old = office.add("squash", "squash", Some(forever.clone()))?;
    let new = office.replace("rebase", "rebase", Some(forever), Some(&old))?;
    assert_eq!(
        office.hold(&old, TODAY)?,
        Hold::Over(Over::Replaced(new.id))
    );
    assert_eq!(office.hold(&new, TODAY)?, Hold::Holds);
    assert!(office.end(&old, "why").is_err(), "the replacement ended it");
    assert!(office.end(&new, "  ").is_err(), "an end needs its reason");
    Ok(())
}

/// Break: keep the first `Sorted` line, or leave the end standing that a later sorting takes back.
#[test]
fn the_last_sorting_counts_and_takes_back_an_end() -> Outcome {
    let mut office = Office::open()?;
    let old = office.add("is the front door's lock changed, or kept", "keep", None)?;
    let task = office.reach(&[], Ends::Task)?;
    office.sort(&old, task, Some("the front door's lock is kept"))?;
    office.end(&old, "written on the wrong one")?;
    let company = Reach::of(Level::Company, Ends::Replaced)?;
    office.sort(&old, company.clone(), None)?;
    assert_eq!(office.hold(&old, TODAY)?, Hold::Holds);
    let ledger = office.ledger()?;
    let sorted = ledger.recorded(old.id).ok_or("no such decision")?;
    assert_eq!(sorted.reach.as_ref(), Some(&company));
    assert_eq!(sorted.settles, "the front door's lock is kept");
    assert_eq!(
        sorted.asked.as_deref(),
        Some("is the front door's lock changed, or kept")
    );
    assert_eq!(sorted.words, "keep");
    assert!(
        office.sort(&old, company.clone(), None).is_err(),
        "it reads so already"
    );
    assert!(
        office.sort(&old, company.clone(), Some(" ")).is_err(),
        "an empty line"
    );
    let key = format!("the key is AKIA{}", "A".repeat(16));
    assert!(
        office.sort(&old, company, Some(&key)).is_err(),
        "a credential"
    );
    assert!(office.end(&old, &key).is_err(), "a credential");
    Ok(())
}

/// Break: check a row against the open rows alone, or a project against nothing.
#[test]
fn a_reach_names_a_task_a_row_and_a_project_that_exist() -> Outcome {
    let office = Office::open()?;
    let refused = |level: Level, ends: Ends| -> Result<String, Box<dyn Error>> {
        match Reach::of(level, ends)?.check(office.folder.store(), &office.projects) {
            Err(CheckError::Refused(refusal)) => Ok(Refusal::to_string(&refusal)),
            other => Err(format!("{other:?}").into()),
        }
    };
    office
        .reach(&["B"], Ends::Rows)?
        .check(office.folder.store(), &office.projects)?;
    let id = &office.task.id;
    assert_eq!(
        refused(office.rows(&["A", "Z"])?, Ends::Rows)?,
        format!("the plan of {id} has no row Z")
    );
    let gone = Level::Task {
        task: "T-9999".parse()?,
        rows: vec![],
    };
    assert_eq!(refused(gone, Ends::Task)?, "T-9999 is no task");
    assert_eq!(
        refused("project:web".parse()?, Ends::Replaced)?,
        "web is no project; there are: core, garden, site"
    );
    Ok(())
}

/// Break: put a repository's or another task's decision among the task's own, or count one that is over as wider.
#[test]
fn a_task_lists_its_own_and_the_wider_ones_that_touch_it() -> Outcome {
    let mut office = Office::open()?;
    let forever = |level: &str| -> Result<Reach, Box<dyn Error>> {
        Ok(Reach::of(level.parse()?, Ends::Replaced)?)
    };
    let row = office.add("row", "w", Some(office.reach(&["A"], Ends::Rows)?))?;
    let whole = office.add("whole", "w", Some(office.reach(&[], Ends::Task)?))?;
    let over = office.add("over", "w", Some(office.reach(&["B"], Ends::Rows)?))?;
    let repo = office.add("repo", "w", Some(forever("acme/site")?))?;
    let project = office.add("project", "w", Some(forever("project:site")?))?;
    let company = office.add("company", "w", Some(forever("company")?))?;
    office.add("elsewhere", "w", Some(forever("acme/infra")?))?;
    office.add("other project", "w", Some(forever("project:core")?))?;
    office.add("used", "w", Some(Reach::of(Level::Company, Ends::Used)?))?;
    let elsewhere = Task {
        id: "T-9999".to_owned(),
        ..Task::default()
    };
    office.task.repos = repositories(&["acme/site"]);

    let ledger = office.ledger()?;
    let moment = Moment::at(office.folder.store(), TODAY.parse()?);
    let holding = ledger.holding(&office.task, &office.projects, &moment);
    let ids =
        |held: &[Held]| held.iter().map(|held| held.decision.id).collect::<Vec<_>>();
    assert_eq!(ids(&holding.own), [row.id, whole.id]);
    assert_eq!(ids(&holding.wider), [repo.id, project.id, company.id]);
    assert_eq!(
        holding.over.iter().map(|(d, _)| d.id).collect::<Vec<_>>(),
        [over.id]
    );
    let counts: Vec<String> = holding
        .wider_counts()
        .iter()
        .map(|(level, count)| format!("{level}: {count}"))
        .collect();
    assert_eq!(
        counts,
        ["acme/site: 1", "project site: 1", "the company: 1"]
    );

    let (a, b) = (["A".parse()?], ["B".parse()?]);
    let for_rows = |rows| {
        holding
            .for_rows(rows)
            .map(|held| held.decision.id)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        (for_rows(&a), holding.beside(&a)),
        (vec![row.id, whole.id], 0)
    );
    assert_eq!((for_rows(&b), holding.beside(&b)), (vec![whole.id], 1));

    let other = ledger.holding(&elsewhere, &office.projects, &moment);
    assert_eq!((other.own.len(), ids(&other.wider)), (0, vec![company.id]));
    let level = ledger.holding_for(&"company".parse()?, &moment);
    assert_eq!((ids(&level.own), level.over.len()), (vec![company.id], 1));
    Ok(())
}

/// Break: print the words of a wider decision, or leave out why one is over.
#[test]
fn the_page_shows_what_holds_with_the_words_then_the_wider_then_the_over() -> Outcome {
    let mut office = Office::open()?;
    office.add(
        "the page has two parts",
        "two parts\nno more",
        Some(office.reach(&["A"], Ends::Rows)?),
    )?;
    office.add(
        "the log is one file",
        "one file",
        Some(office.reach(&["B"], Ends::Rows)?),
    )?;
    office.add(
        "squash here",
        "squash",
        Some(Reach::of(REPO.parse()?, Ends::Replaced)?),
    )?;
    office.add(
        "tests run in the lane",
        "lane",
        Some(Reach::of(Level::Company, Ends::Replaced)?),
    )?;
    office.add("which name", "the short one", None)?;
    let ledger = office.ledger()?;
    let moment = Moment::at(office.folder.store(), TODAY.parse()?);
    let page = ledger
        .holding(&office.task, &office.projects, &moment)
        .page(&office.task);
    let id = &office.task.id;
    assert_eq!(
        page,
        format!(
            "# {OWNER}'s decisions for {id} Record decisions\n\n\
             co writes this page. What holds now: `co decision list {id}`.\n\n\
             ## Holding: 1\n\n\
             - P-0001 2026-12-17: the page has two parts (row A; until its rows are done)\n\
             \x20 > two parts\n\
             \x20 > no more\n\n\
             ## Wider: 2\n\n\
             - P-0003 2026-12-17: squash here ({REPO}; until another replaces it)\n\
             - For the company: 1, `co decision list --for company` prints them.\n\n\
             ## Over: 1\n\n\
             - P-0002 2026-12-17: the log is one file (its rows are done)\n\n\
             Not sorted yet: 1. `co recall` finds them.\n"
        )
    );
    Ok(())
}

/// Two members' open rows, and one row done.
const SHARED: &str = "| row | owner | state |\n|---|---|---|\n\
    | **A.** the page | dev-1 | open |\n| **B.** the log | dev-1 | done |\n| **C.** the board | dev-3 | open |\n";

/// A member reads what holds for its open rows and their task once: then only what was recorded or sorted since, and
/// what is over never. Breaks: leave the line out of the comparison, and each decision comes with every look; take a
/// done row for its own, and it reads the rule of a row nobody works on.
#[test]
fn a_decision_is_unseen_until_its_line_was_shown() -> Outcome {
    let mut office = Office::open()?;
    office.plan(SHARED)?;
    office.add(
        "the page is blue",
        "blue",
        Some(office.reach(&["A"], Ends::Task)?),
    )?;
    office.add(
        "the log is short",
        "short",
        Some(office.reach(&["B"], Ends::Task)?),
    )?;
    office.add(
        "the board is round",
        "round",
        Some(office.reach(&["C"], Ends::Task)?),
    )?;
    office.add(
        "all is tested",
        "tested",
        Some(office.reach(&[], Ends::Task)?),
    )?;
    let old = office.add("the page is wide", "wide", None)?;
    let own = office.own("dev-1")?;
    assert_eq!(
        office.unseen(&own, None)?,
        ["the page is blue", "all is tested"]
    );
    let shown = office.ledger()?.lines();
    assert_eq!(office.unseen(&own, Some((shown, &own)))?, [""; 0]);

    office.sort(&old, office.reach(&["A"], Ends::Task)?, None)?;
    let blue = office.ledger()?.lines();
    office.add(
        "the page is fast",
        "fast",
        Some(office.reach(&["A"], Ends::Task)?),
    )?;
    assert_eq!(
        office.unseen(&own, Some((shown, &own)))?,
        ["the page is wide", "the page is fast"]
    );
    assert_eq!(
        office.unseen(&own, Some((blue, &own)))?,
        ["the page is fast"]
    );
    office.end(&old, "the page is gone")?;
    assert_eq!(
        office.unseen(&own, Some((shown, &own)))?,
        ["the page is fast"]
    );
    Ok(())
}

/// A row that comes to a member, with a take or by the plan alone, brings what holds for it, however old; what holds
/// for the whole task comes with the first of its rows. Break: compare the line alone, and the row's new owner never
/// reads what was decided before.
#[test]
fn a_row_brings_its_new_owner_what_holds_for_it() -> Outcome {
    let mut office = Office::open()?;
    office.plan(SHARED)?;
    office.add(
        "all is tested",
        "tested",
        Some(office.reach(&[], Ends::Task)?),
    )?;
    office.add(
        "the board is round",
        "round",
        Some(office.reach(&["C"], Ends::Task)?),
    )?;
    let shown = office.ledger()?.lines();
    let before = office.own("dev-1")?;
    office.plan(&SHARED.replace("dev-3", "dev-1"))?;
    let now = office.own("dev-1")?;
    assert_eq!(
        office.unseen(&now, Some((shown, &before)))?,
        ["the board is round"]
    );
    let none = OwnRows::default();
    assert_eq!(
        office.unseen(&now, Some((shown, &none)))?,
        ["all is tested", "the board is round"]
    );
    assert_eq!(office.unseen(&none, None)?, [""; 0]);
    Ok(())
}
