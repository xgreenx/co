//! An older decision in the place of a question to the owner: what is refused, whom it covers, and when it settles.

use std::fs;

use co_core::{
    Build,
    DecisionId,
    DifferenceId,
    company::OWNER,
};
use co_fixtures::tasks::{
    REPO,
    session,
    step,
};
use co_ledger::{
    Projects,
    Signature,
    decisions::{
        DifferencePlans,
        DifferenceStand,
        DifferenceState,
        DifferenceStates,
        Draft,
        Ends,
        Kept,
        Level,
        Message,
        Moment,
        Otherwise,
        People,
        Quoted,
        Reach,
        Reader,
        RowWork,
        Says,
        Scales,
        Settled,
        Spoken,
        Wanted,
    },
};
use co_store::{
    WordLack,
    roster::Directory,
    stamp::UtcDay as _,
    store::Store,
    task::{
        Step,
        Tasks as _,
    },
};
use jiff::civil::Date;

use crate::{
    decisions::approvals,
    word::{
        Outcome,
        Shop,
        TASK,
        message,
        otherwise,
    },
};

/// What an older decision on the coffee says, with why it fits.
const WILL_DO: &str = "Coffee will do; fits: it says the same";

/// A draft that holds for `level` until `ends` and asks for nothing.
fn rule(level: Level, ends: Ends) -> Outcome<impl FnOnce(Draft) -> Draft> {
    let reach = Reach::of(level, ends)?;
    Ok(|draft| Draft {
        reach: Some(reach),
        wanted: Some(Wanted::Nothing),
        owes_word: false,
        ..draft
    })
}

fn company() -> Outcome<impl FnOnce(Draft) -> Draft> {
    rule(Level::Company, Ends::Replaced)
}

impl Shop {
    /// A decision for the company with the words `text`, said in the minute `n`.
    fn rules(&self, n: u32, text: &str) -> Outcome<DecisionId> {
        self.order(TASK, &message(n, text)?, &[], company()?)
    }

    /// What `ask` reads of an older decision now.
    fn scales<T>(&self, ask: impl FnOnce(&Scales<'_, '_, Store>) -> T) -> Outcome<T> {
        let (store, ledger) = (self.0.store(), self.ledger()?);
        let moment = Moment::at(store, store.now().utc_day());
        Ok(ask(&Scales {
            ledger: &ledger,
            moment: &moment,
            projects: &Projects::default(),
        }))
    }

    /// Why `by`, as a command gives it, cannot settle a difference from `order`; where its words stand, else.
    fn quotes(&self, order: DecisionId, by: &str) -> Outcome<Result<Quoted, String>> {
        let by = by.parse()?;
        self.scales(|scales| {
            let order = scales.ledger.recorded(order).expect("the order");
            scales.quoted(order, &by).map_err(|why| why.to_string())
        })
    }

    /// `by` says that the older decision behind `id` fits, or doubts it.
    fn fits(&self, id: DifferenceId, by: &str, doubt: Option<&str>) -> Outcome {
        let signature = Signature {
            by,
            at: "2026-12-17T12:00:00+00:00".parse()?,
        };
        let fits = self.ledger()?.fit(id, doubt, signature, &approvals())?;
        let store = self.0.store();
        store.write(|write| write.add_rows(&[fits.line()], "it fits"))?;
        Ok(())
    }

    /// The sentence on the coffee, in an order of the tea, that `older` is said to settle.
    fn settled(&self, older: DecisionId) -> Outcome<DifferenceId> {
        let said = message(9, "Pour the tea. Coffee if it is out.")?;
        let order = self.order(TASK, &said, &["T-0001/Tea=Pour the tea."], |d| d)?;
        let says = Says {
            settled: vec![format!("2={older}: {WILL_DO}").parse()?],
            ..otherwise(&["nothing"])?
        };
        Ok(self.says(order, &says, &["Tea"])?.otherwise[0].id)
    }

    /// The order of the tea, with the one difference that `by` is said to settle.
    fn differs(&self, by: &str) -> Outcome<DifferenceId> {
        let said = message(9, "Pour the tea.")?;
        let order = self.order(TASK, &said, &["T-0001/Tea=Pour the tea."], |d| d)?;
        let says = otherwise(&[&format!("1: coffee; why: the tea is out; by {by}")])?;
        Ok(self.says(order, &says, &[])?.otherwise[0].id)
    }

    /// How `row` stands on its one difference, where the owner answered nothing.
    fn stand(
        &self,
        row: &str,
        told: DifferenceState,
    ) -> Outcome<Option<DifferenceStand>> {
        let id: DifferenceId = self.differing()?;
        let states: DifferenceStates = [(id, told)].into_iter().collect();
        let lacks = self.lacks(row, Some(&states))?;
        Ok(lacks.into_iter().find_map(|lack| match lack {
            WordLack::Difference(_, stand) => stand,
            _ => None,
        }))
    }

    /// How `id` stands for a reader of finished work too.
    fn stand_by(
        &self,
        id: DifferenceId,
        told: DifferenceState,
    ) -> Outcome<Option<DifferenceStand>> {
        self.stand_on(self.0.store().now().utc_day(), id, told)
    }

    /// The same on `day`.
    fn stand_on(
        &self,
        day: Date,
        id: DifferenceId,
        told: DifferenceState,
    ) -> Outcome<Option<DifferenceStand>> {
        let (store, ledger) = (self.0.store(), self.ledger()?);
        let tasks = store.tasks()?.tasks;
        let all = ledger.all_by_older();
        let plans = DifferencePlans::of(&ledger, &tasks, |id| store.plan(id), all)?;
        let scales = Scales {
            ledger: &ledger,
            moment: &Moment::at(store, day),
            projects: &Projects::default(),
        };
        let held = ledger.difference(id).ok_or("no difference")?;
        Ok(scales.stand_by(held, &plans, told))
    }

    /// An older decision that holds for `rows` of [`TASK`] until `ends`, and a difference on the feature of the tea that it is said
    /// to settle.
    fn older_on(&self, rows: &[&str], ends: Ends) -> Outcome<(DecisionId, DifferenceId)> {
        let level = Level::Task {
            task: TASK.parse()?,
            rows: rows
                .iter()
                .map(|row| row.parse())
                .collect::<Result<_, _>>()?,
        };
        let older = self.order(TASK, &message(1, COFFEE)?, &[], rule(level, ends)?)?;
        let id =
            self.differs(&format!("{older}=Coffee will do; fits: it is the same cup"))?;
        Ok((older, id))
    }

    /// Writes the plan with the two rows of the tea in the states `tea` and `pot`.
    fn rows_are(&self, tea: &str, pot: &str) -> Outcome {
        self.plans(&format!(
            "| task | owner | feature | what | gives | state |\n|---|---|---|---|---|---|\n\
             | Tea | free (developer) | Tea | pours it | tea | {tea} |\n\
             | Pot | free (developer) | Tea | holds it | a pot | {pot} |\n"
        ))
    }

    fn differing(&self) -> Outcome<DifferenceId> {
        let waiting = self.ledger()?;
        let order = waiting.current().last().ok_or("no order")?.id;
        let first = waiting.differences(order).next().ok_or("no difference")?;
        Ok(first.id)
    }
}

const COFFEE: &str = "Coffee will do when tea is out.";

/// Breaks: settle by a decision that is over, was a go for one act, is not older, whose words nothing proves, or that nobody sorted; by words that the owner did not
/// say there; or by our own question.
#[test]
fn an_older_decision_settles_by_its_own_words_while_it_holds() -> Outcome {
    let shop = Shop::open()?;
    let holds = shop.rules(1, COFFEE)?;
    let used = shop.order(
        TASK,
        &message(2, COFFEE)?,
        &[],
        rule(Level::Company, Ends::Used)?,
    )?;
    let unsorted = shop.order(TASK, &message(3, COFFEE)?, &[], |draft| Draft {
        reach: None,
        wanted: Some(Wanted::Nothing),
        ..draft
    })?;
    let replaced = shop.rules(4, COFFEE)?;
    let sentence = "“May coffee do?”: yes, when tea is out";
    let page = shop.order(TASK, &message(6, "yes, when tea is out")?, &[], |draft| {
        let draft = company().expect("a reach")(draft);
        Draft {
            message: None,
            word: Some(Spoken {
                id: "W-0001".parse().expect("a word"),
                sentence: sentence.to_owned(),
                way: Default::default(),
            }),
            ..draft
        }
    })?;
    let from_memory = |source: &str| {
        let source = source.parse();
        shop.order(TASK, &message(7, COFFEE)?, &[], |draft| Draft {
            message: None,
            source: source.expect("a source"),
            ..company().expect("a reach")(draft)
        })
    };
    let folder = shop.0.store().root().join("T-0001");
    fs::create_dir_all(&folder)?;
    fs::write(folder.join("intake.md"), format!("{OWNER}: \"{COFFEE}\"\n"))?;
    let (unproven, copied) = (
        from_memory("chat:2")?,
        from_memory(".tasks/T-0001/intake.md:1")?,
    );
    let order = shop.order(TASK, &message(8, "Pour the tea.")?, &[], company()?)?;
    let later = shop.rules(9, COFFEE)?;
    shop.order(TASK, &message(10, "No coffee.")?, &[], |draft| Draft {
        supersedes: Some(replaced),
        ..company().expect("a reach")(draft)
    })?;

    let quote = |id: DecisionId, words: &str| {
        shop.quotes(order, &format!("{id}={words}; fits: it is the same cup"))
    };
    assert_eq!(quote(holds, "Coffee will do")?, Ok(Quoted::Own));
    assert_eq!(quote(page, "when tea is out")?, Ok(Quoted::Own));
    assert_eq!(quote(copied, "Coffee will do")?, Ok(Quoted::Own));
    for (id, words, why) in [
        (used, "Coffee will do", "it is over, used"),
        (unsorted, "Coffee will do", "nobody has said for whom"),
        (replaced, "Coffee will do", "it is over, replaced by"),
        (later, "Coffee will do", "did not say it before"),
        (unproven, "Coffee will do", "is not proven"),
        (holds, "Coffee is fine", "did not say"),
        (page, "May coffee do?", "never our question"),
    ] {
        let refused = quote(id, words)?.expect_err("it settles nothing");
        assert!(refused.contains(why), "{why}: {refused}");
    }
    Ok(())
}

/// Breaks: bring in words by another decision on the same message, which is over; or refuse words that are nobody's own.
#[test]
fn the_words_of_another_decision_on_the_message_are_refused() -> Outcome {
    let shop = Shop::open()?;
    let said = message(1, "Drop the old cups. Coffee will do today. Thanks a lot.")?;
    let words = |words: &'static str, ends: Ends| -> Outcome<DecisionId> {
        let with = rule(Level::Company, ends)?;
        shop.order(TASK, &said, &[], |draft| Draft {
            words: words.to_owned(),
            ..with(draft)
        })
    };
    let cups = words("Drop the old cups.", Ends::Replaced)?;
    let coffee = words("Coffee will do today.", Ends::Used)?;
    let order = shop.rules(3, "Pour the tea.")?;
    let quote = |words: &str| {
        shop.quotes(order, &format!("{cups}={words}; fits: it is the same cup"))
    };
    let refused = quote("Coffee will do")?.expect_err("another's words");
    assert!(
        refused.contains(&format!("are words of {coffee}, which is over")),
        "{refused}"
    );
    assert_eq!(quote("old cups")?, Ok(Quoted::Own));
    assert_eq!(quote("Thanks a lot")?, Ok(Quoted::Beside));
    Ok(())
}

/// Breaks: let a decision for one row, one repository or one task settle what is done in another.
#[test]
fn an_older_decision_covers_each_repository_of_the_row() -> Outcome {
    let shop = Shop::open()?;
    let task = |rows: &[&str]| -> Outcome<Level> {
        Ok(Level::Task {
            task: TASK.parse()?,
            rows: rows
                .iter()
                .map(|row| row.parse())
                .collect::<Result<_, _>>()?,
        })
    };
    let for_row = shop.order(
        TASK,
        &message(1, COFFEE)?,
        &[],
        rule(task(&["Tea"])?, Ends::Task)?,
    )?;
    let for_task = shop.order(
        TASK,
        &message(2, COFFEE)?,
        &[],
        rule(task(&[])?, Ends::Task)?,
    )?;
    let here = Level::Repository(REPO.parse()?);
    let for_repo =
        shop.order(TASK, &message(3, COFFEE)?, &[], rule(here, Ends::Replaced)?)?;
    let for_all = shop.rules(4, COFFEE)?;
    let work = |row: &str, repos: &[&str]| -> Outcome<RowWork> {
        Ok(RowWork {
            text: shop.row(row)?,
            repos: repos
                .iter()
                .map(|repo| repo.parse())
                .collect::<Result<_, _>>()?,
        })
    };
    let (tea, pot) = (work("Tea", &[REPO])?, work("Pot", &[REPO])?);
    let (both, none) = (work("Tea", &[REPO, "ada/other"])?, work("Tea", &[])?);
    for (id, covers) in [
        (for_row, [true, false, true, true]),
        (for_task, [true, true, true, true]),
        (for_repo, [true, true, false, false]),
        (for_all, [true, true, true, true]),
    ] {
        let found = shop.scales(|scales| {
            let older = scales.ledger.recorded(id).expect("the decision");
            [&tea, &pot, &both, &none].map(|row| scales.covers_row(older, row))
        })?;
        assert_eq!(found, covers, "{id}");
    }
    let orders = shop.scales(|scales| {
        let held = |id| scales.ledger.recorded(id).expect("the decision");
        let order = held(for_task);
        [for_row, for_task, for_repo, for_all]
            .map(|id| scales.covers_order(held(id), order))
    })?;
    assert_eq!(
        orders,
        [false, true, true, true],
        "an order for the whole task"
    );
    Ok(())
}

/// Breaks: go on before the second person spoke, or ask the owner then; go on after a doubt, or after the older decision was replaced;
/// or let an older decision count before the owner's own answer.
#[test]
fn a_difference_goes_ahead_by_an_older_decision_once_it_is_confirmed() -> Outcome {
    let shop = Shop::open()?;
    let older = shop.rules(1, COFFEE)?;
    let id =
        shop.differs(&format!("{older}=Coffee will do; fits: it is the same cup"))?;
    let none = DifferenceState::NotAsked;
    assert_eq!(shop.stand("Tea", none)?, Some(DifferenceStand::Unconfirmed));
    let own = shop.fits(id, "ada", None).expect_err("her own word");
    assert!(own.to_string().contains("your own word"), "{own}");

    shop.fits(id, "bob", None)?;
    assert_eq!(shop.stand("Tea", none)?, None, "it goes ahead");
    let refused = DifferenceState::Refused;
    assert_eq!(
        shop.stand("Tea", refused)?,
        Some(DifferenceStand::Asked(refused)),
        "the owner's answer is newer"
    );
    let again = shop.fits(id, "eve", Some("no")).expect_err("it is said");
    assert!(again.to_string().contains("bob confirmed"), "{again}");

    let states: DifferenceStates = [(id, none)].into_iter().collect();
    shop.order(TASK, &message(20, "No coffee.")?, &[], |draft| Draft {
        supersedes: Some(older),
        ..company().expect("a reach")(draft)
    })?;
    let lacks = shop.lacks("Tea", Some(&states))?;
    let lapsed = WordLack::Difference(id, Some(DifferenceStand::Lapsed));
    assert!(lacks.contains(&lapsed), "{lacks:?}");
    Ok(())
}

/// Breaks: hold an older decision against a row that is done while an open one is left, or once none is.
#[test]
fn a_difference_stands_by_its_open_rows_before_those_that_are_done() -> Outcome {
    let shop = Shop::open()?;
    let (_, id) = shop.older_on(&["Pot"], Ends::Task)?;
    shop.fits(id, "bob", None)?;
    for (tea, pot, stand) in [
        ("done", "open", DifferenceStand::Settled),
        ("open", "done", DifferenceStand::Lapsed),
        ("done", "done", DifferenceStand::Settled),
    ] {
        shop.rows_are(tea, pot)?;
        let stands = shop.stand_by(id, DifferenceState::NotAsked)?;
        assert_eq!(stands, Some(stand), "the tea is {tea}, the pot {pot}");
    }
    Ok(())
}

/// Breaks: end what was settled with the rows or the task that it was done in; keep it once the older decision was replaced; or wait for a
/// second person where the work is over.
#[test]
fn finished_work_stays_settled_until_the_older_decision_is_overturned() -> Outcome {
    let none = DifferenceState::NotAsked;
    let settled = Some(DifferenceStand::Settled);
    for (rows, ends) in [(&["Tea", "Pot"][..], Ends::Rows), (&[], Ends::Task)] {
        let shop = Shop::open()?;
        let (older, id) = shop.older_on(rows, ends)?;
        let waits = Some(DifferenceStand::Unconfirmed);
        assert_eq!(shop.stand_by(id, none)?, waits);
        shop.rows_are("done", "done")?;
        assert_eq!(shop.stand_by(id, none)?, None, "nobody spoke in time");
        shop.fits(id, "bob", None)?;
        assert_eq!(shop.stand_by(id, none)?, settled, "its rows are done");

        let done = step(Step::Done, "finished: shipped");
        shop.0.append(TASK, &session("local_manager"), done, None)?;
        assert_eq!(shop.stand_by(id, none)?, settled, "its task is closed");

        shop.order("T-0008", &message(20, "No coffee.")?, &[], |draft| Draft {
            supersedes: Some(older),
            ..company().expect("a reach")(draft)
        })?;
        let lapsed = Some(DifferenceStand::Lapsed);
        assert_eq!(shop.stand_by(id, none)?, lapsed, "it was replaced");
    }
    Ok(())
}

/// Breaks: take a last day that went by for the end of what was done before it; or go on with open work after that day.
#[test]
fn finished_work_stays_settled_after_the_last_day_of_the_older_decision() -> Outcome {
    let shop = Shop::open()?;
    let none = DifferenceState::NotAsked;
    let last = "2099-12-30".parse()?;
    let older = shop.order(
        TASK,
        &message(1, COFFEE)?,
        &[],
        rule(Level::Company, Ends::On(last))?,
    )?;
    let id =
        shop.differs(&format!("{older}=Coffee will do; fits: it is the same cup"))?;
    shop.fits(id, "bob", None)?;
    let after = "2099-12-31".parse()?;
    let lapsed = Some(DifferenceStand::Lapsed);
    assert_eq!(shop.stand_on(after, id, none)?, lapsed, "a row is open");
    shop.rows_are("done", "done")?;
    let settled = Some(DifferenceStand::Settled);
    assert_eq!(shop.stand_on(after, id, none)?, settled);
    Ok(())
}

/// Break: hold an older decision against the whole order for a difference on a feature that the order asks for no more.
#[test]
fn a_difference_on_a_feature_that_is_not_wanted_stands_nowhere() -> Outcome {
    let shop = Shop::open()?;
    let said = message(9, "Pour the tea. Bake the cake.")?;
    let (tea, cake) = ("T-0001/Tea=Pour the tea.", "T-0001/Cake=Bake the cake.");
    let older = shop.rules(1, COFFEE)?;
    let order = shop.order(TASK, &said, &[tea, cake], |d| d)?;
    let by = format!("by {older}=Coffee will do; fits: it is the same cup");
    let says = otherwise(&[&format!("Tea: coffee; why: the tea is out; {by}")])?;
    let id = shop.says(order, &says, &[])?.otherwise[0].id;
    shop.fits(id, "bob", None)?;
    let none = DifferenceState::NotAsked;
    assert_eq!(shop.stand_by(id, none)?, Some(DifferenceStand::Settled));
    shop.asks_for(order, &said, &[cake])?;
    assert_eq!(shop.stand_by(id, none)?, None);
    Ok(())
}

/// Breaks: hold an older decision against the whole order for a difference that no row has any more; or leave out the owner's answer.
#[test]
fn a_difference_that_its_rows_dropped_stands_nowhere() -> Outcome {
    let shop = Shop::open()?;
    let older = shop.rules(1, COFFEE)?;
    let said = message(9, "Pour the tea.")?;
    let order = shop.order(TASK, &said, &["T-0001/Tea=Pour the tea."], |d| d)?;
    let by = format!("by {older}=Coffee will do; fits: it is the same cup");
    let says = otherwise(&[&format!("1: coffee; why: the tea is out; {by}")])?;
    let id = shop.says(order, &says, &["Tea"])?.otherwise[0].id;
    shop.fits(id, "bob", None)?;
    let none = DifferenceState::NotAsked;
    assert_eq!(shop.stand_by(id, none)?, Some(DifferenceStand::Settled));

    let drops = Says {
        dropped: vec!["d1".parse()?],
        ..Says::default()
    };
    shop.says(order, &drops, &["Tea"])?;
    assert_eq!(shop.stand_by(id, none)?, None);
    let waits = DifferenceState::Waits;
    let asked = Some(DifferenceStand::Asked(waits));
    assert_eq!(shop.stand_by(id, waits)?, asked);
    Ok(())
}

/// Break: let a doubted difference go ahead.
#[test]
fn a_doubt_leaves_the_question_to_the_owner() -> Outcome {
    let shop = Shop::open()?;
    let older = shop.rules(1, COFFEE)?;
    let id =
        shop.differs(&format!("{older}=Coffee will do; fits: it is the same cup"))?;
    shop.fits(id, "bob", Some("that was for guests"))?;
    let stand = shop.stand("Tea", DifferenceState::NotAsked)?;
    assert_eq!(stand, Some(DifferenceStand::Lapsed));
    let agreed = shop.stand("Tea", DifferenceState::Agreed)?;
    assert_eq!(agreed, None, "the owner said yes");
    Ok(())
}

/// Breaks: give a sentence its place by an older decision before the second person spoke; keep it after that decision was replaced; or
/// let the rows rest for a wish without work while the owner has the question.
#[test]
fn a_sentence_settled_by_an_older_decision_has_a_place_while_that_holds() -> Outcome {
    let shop = Shop::open()?;
    let older = shop.rules(1, COFFEE)?;
    let id = shop.settled(older)?;
    let order = id.order;
    let states = DifferenceStates::default();
    let rests = |stand| vec![WordLack::Sentence(id, stand)];
    let lacks = || shop.lacks("Tea", Some(&states));
    assert_eq!(lacks()?, rests(DifferenceStand::Unconfirmed));
    let asked: DifferenceStates = [(id, DifferenceState::Waits)].into_iter().collect();
    assert_eq!(
        shop.lacks("Tea", Some(&asked))?,
        [],
        "the owner has the question"
    );
    shop.fits(id, "bob", None)?;
    assert_eq!(lacks()?, []);

    let newer = shop.order(TASK, &message(20, COFFEE)?, &[], |draft| Draft {
        supersedes: Some(older),
        ..company().expect("a reach")(draft)
    })?;
    assert_eq!(lacks()?, rests(DifferenceStand::Lapsed));
    let same = Says {
        settled: vec![format!("2={older}: {WILL_DO}").parse()?],
        ..Says::default()
    };
    let refused = shop.refused(order, &same, &[])?;
    assert!(refused.contains("not taken there again"), "{refused}");
    let other = Says {
        settled: vec![format!("2={newer}: Coffee will do; fits: the same").parse()?],
        ..Says::default()
    };
    shop.says(order, &other, &[])?;
    Ok(())
}

/// Breaks: keep a sentence at the wrong older decision for good; take its place while the owner has the question, or has said yes, or
/// where nobody told that; or go on calling the second person for a place that is gone.
#[test]
fn a_sentence_leaves_an_older_decision_that_did_not_settle_it() -> Outcome {
    let says_nothing = || -> Outcome<Says> {
        Ok(Says {
            no_wish: "2".parse()?,
            ..Says::default()
        })
    };
    for state in [DifferenceState::NotAsked, DifferenceState::Refused] {
        let shop = Shop::open()?;
        let older = shop.rules(1, COFFEE)?;
        let id = shop.settled(older)?;
        let order = id.order;
        assert_eq!(shop.ledger()?.unconfirmed_differences(), [id]);
        let states = |state| -> DifferenceStates { [(id, state)].into_iter().collect() };
        for (told, why) in [
            (None, "is not known here"),
            (Some(states(DifferenceState::Waits)), "keeps its place"),
            (Some(states(DifferenceState::Agreed)), "keeps its place"),
        ] {
            let refused = shop
                .says_where(told.as_ref(), order, &says_nothing()?, [&[], &[]])
                .expect_err(why);
            assert!(refused.to_string().contains(why), "{refused}");
        }
        let told = states(state);
        shop.says_where(Some(&told), order, &says_nothing()?, [&[], &[]])?;
        assert_eq!(shop.lacks("Tea", Some(&told))?, []);
        assert!(!shop.is_needed(id)?, "no question rests on it");
        assert_eq!(shop.ledger()?.unconfirmed_differences(), []);
        let late = shop.fits(id, "bob", None).expect_err("its place is gone");
        assert!(late.to_string().contains("another place"), "{late}");
    }
    Ok(())
}

/// Breaks: take an older decision for a sentence again after the owner's no or a doubt, in the same words, in another quote or for
/// another reason; refuse the same word once more while it stands, or give it a new difference; refuse another older decision; or
/// keep the no from the second person.
#[test]
fn an_older_decision_is_named_once_for_a_sentence() -> Outcome {
    let shop = Shop::open()?;
    let [older, other] = [(1, COFFEE), (2, "Coffee is fine too.")]
        .map(|(day, words)| shop.rules(day, words));
    let (older, other) = (older?, other?);
    let id = shop.settled(older)?;
    let order = id.order;
    let settled = |by: String| -> Outcome<Says> {
        Ok(Says {
            settled: vec![format!("2={by}").parse()?],
            ..Says::default()
        })
    };
    let same = settled(format!("{older}: {WILL_DO}"))?;
    let states = |state| -> DifferenceStates { [(id, state)].into_iter().collect() };
    for told in [
        None,
        Some(states(DifferenceState::NotAsked)),
        Some(states(DifferenceState::Waits)),
        Some(states(DifferenceState::Agreed)),
    ] {
        let given = shop.says_where(told.as_ref(), order, &same, [&[], &[]])?;
        assert!(given.otherwise.is_empty(), "{told:?}: {given:?}");
        assert_eq!(shop.ledger()?.unconfirmed_differences(), [id]);
    }
    let told = states(DifferenceState::Refused);
    for again in [
        WILL_DO,
        "Coffee will do; fits: it is the same cup",
        "Coffee; fits: it says the same",
    ] {
        let refused = shop
            .says_where(
                Some(&told),
                order,
                &settled(format!("{older}: {again}"))?,
                [&[], &[]],
            )
            .expect_err(again);
        assert!(
            refused.to_string().contains("not taken there again"),
            "{refused}"
        );
    }
    let by_other = settled(format!("{other}: Coffee is fine; fits: it says so"))?;
    let given = shop.says_where(Some(&told), order, &by_other, [&[], &[]])?;
    shop.fits(given.otherwise[0].id, "bob", Some("The cup is another"))?;
    let doubted = shop
        .says(order, &by_other, &[])
        .expect_err("it got a doubt");
    assert!(
        doubted.to_string().contains("not taken there again"),
        "{doubted}"
    );
    let ledger = shop.ledger()?;
    let refused = ledger.refused(order, &told);
    assert_eq!(refused.iter().map(|one| one.id).collect::<Vec<_>>(), [id]);
    // Another place took the first one away.
    shop.says(order, &same, &[]).expect_err("it is gone");
    Ok(())
}

/// Breaks: leave out a later decision that speaks of the subject since it is for another task, a wider level or one act, or since only
/// its day is known; name one from before; or find it by the older words alone.
#[test]
fn the_later_words_on_a_subject_are_found_wherever_they_hold() -> Outcome {
    let shop = Shop::open()?;
    for n in 30..50 {
        shop.rules(n, &format!("Paint wall number {n} in a light colour."))?;
    }
    let before = shop.rules(1, "Coffee and tea stand on the counter.")?;
    let older = shop.rules(2, "Small cups need no lid.")?;
    let sealed = Level::Task {
        task: "T-0008".parse()?,
        rows: Vec::new(),
    };
    let near = shop.order(
        "T-0008",
        &message(3, "Every cup gets a lid from now on, small cups too.")?,
        &[],
        rule(sealed, Ends::Task)?,
    )?;
    let act = shop.order(
        TASK,
        &message(4, "Put a lid on the small cups today.")?,
        &[],
        rule(Level::Company, Ends::Used)?,
    )?;
    let other_words = shop.rules(5, "Takeaway beakers are closed before they leave.")?;
    let same_day =
        shop.order(TASK, &message(7, "No lid is ever needed.")?, &[], |draft| {
            Draft {
                said: "2026-12-17".parse().expect("a day"),
                ..company().expect("a reach")(draft)
            }
        })?;
    let order = shop.rules(6, "Takeaway beakers are closed by the guest.")?;
    let later = shop.scales(|scales| {
        let held = |id| scales.ledger.recorded(id).expect("the decision");
        let later = scales.ledger.later(held(older), "no lid", held(order));
        later.iter().map(|one| one.id).collect::<Vec<_>>()
    })?;
    for id in [near, act, other_words, same_day] {
        assert!(later.contains(&id), "{id}: {later:?}");
    }
    for id in [before, older, order] {
        assert!(!later.contains(&id), "{id}: {later:?}");
    }
    Ok(())
}

/// Breaks: show a second person a text that stays with others as if it were all; or show a difference to who may not read the older words.
#[test]
fn who_may_not_read_a_text_gets_no_whole_case() -> Outcome {
    let shop = Shop::open()?;
    let sealed = shop.order("T-0008", &message(1, COFFEE)?, &[], company()?)?;
    let id = shop.differs(&format!(
        "{sealed}=Coffee will do; fits: it is the same cup"
    ))?;
    let store = shop.0.store();
    for (key, whole) in [("keeper", true), ("developer", false)] {
        let session = session(&format!("local_{key}"));
        let closed = Build::compiled().closed_tasks()?;
        let reader = Reader::member(store.reading(), &session, closed);
        let (is_whole, shown) = shop.scales(|scales| {
            let case = scales.ledger.case(id, scales, &reader).expect("a case");
            let held = scales.ledger.difference(id).expect("the difference");
            (
                case.older_texts.is_whole(),
                scales.ledger.shows_difference(held, store, &reader),
            )
        })?;
        assert_eq!((is_whole, shown), (whole, whole), "{key}");
    }
    Ok(())
}

/// Breaks: take `; by` in a reason for an older decision; lose one; or take one without its words or its reason.
#[test]
fn an_older_decision_reads_back_as_it_was_given() -> Outcome {
    for said in [
        "2: tea; why: late; by P-0001=yes; no; fits: the same",
        "2: tea; why: late; by hand",
    ] {
        assert_eq!(said.parse::<Otherwise>()?.to_string(), said);
    }
    for said in ["1,3", "1,3=P-0001: it = all; fits: the same"] {
        assert_eq!(said.parse::<Settled>()?.to_string(), said);
    }
    for wrong in [
        "1=P-0001",
        "1=P-0001: yes",
        "1=P-0001: ; fits: so",
        "1=: yes; fits: so",
    ] {
        assert!(wrong.parse::<Settled>().is_err(), "{wrong}");
    }
    assert!(
        "2: tea; why: late; by P-0001=yes"
            .parse::<Otherwise>()
            .is_err()
    );
    Ok(())
}

impl Shop {
    /// Who may speak as the second person on `id`, which stands on the rows named `rows` of [`TASK`].
    fn seconds(&self, id: DifferenceId, rows: &[&str]) -> Outcome<Vec<String>> {
        let store = self.0.store();
        let rows = rows.iter().map(|row| -> Outcome<RowWork> {
            Ok(RowWork {
                text: self.row(row)?,
                repos: Vec::new(),
            })
        });
        let rows = rows.collect::<Result<Vec<_>, _>>()?;
        let found = self.scales(|scales| {
            let held = scales.ledger.difference(id).expect("the difference");
            let people = People::load(store.reading(), self.0.build())?;
            scales.seconds(held, &rows, &people)
        })?;
        Ok(found?)
    }

    /// Whatever `ada` said was said by the member with the session `session`.
    fn said_by(&self, session: &str) -> Outcome {
        let directory = Directory::load(self.0.store().reading())?;
        let log = self.0.root().join("decisions/events.jsonl");
        let text = fs::read_to_string(&log)?;
        let said = text.replace("\"ada\"", &format!("{:?}", directory.label(session)));
        assert_ne!(said, text);
        Ok(fs::write(log, said)?)
    }
}

/// Breaks: let the one who gave a difference confirm it, or a lead a lead's; or name somebody who may not read a text, a later one too,
/// so that the owner is not asked where nobody is left.
#[test]
fn the_second_person_is_beside_whoever_gave_the_word() -> Outcome {
    let shop = || -> Outcome<(Shop, DifferenceId)> {
        let shop = Shop::open()?;
        let older = shop.rules(1, COFFEE)?;
        let id =
            shop.differs(&format!("{older}=Coffee will do; fits: it is the same cup"))?;
        Ok((shop, id))
    };
    let (of_manager, id) = shop()?;
    of_manager.said_by("local_manager")?;
    for rows in [&["Tea"][..], &[]] {
        assert_eq!(of_manager.seconds(id, rows)?, ["local_team-lead"]);
    }
    let (of_lead, id) = shop()?;
    of_lead.said_by("local_team-lead")?;
    // The keeper manages a task of their own.
    assert_eq!(
        of_lead.seconds(id, &["Tea"])?,
        ["local_keeper", "local_manager"]
    );

    let level = Level::Task {
        task: "T-0008".parse()?,
        rows: Vec::new(),
    };
    let sealed = rule(level, Ends::Task)?;
    let text = "Coffee will never do when tea is out.";
    of_manager.order("T-0008", &message(5, text)?, &[], sealed)?;
    assert_eq!(
        of_manager.seconds(id, &["Tea"])?,
        Vec::<String>::new(),
        "a later word stays with others"
    );
    Ok(())
}

/// Breaks: pass over the owner's no, an open question or a doubt by the same difference with an older decision behind it; do so where
/// nobody tells how it stands; or refuse the older decision while nobody was asked.
#[test]
fn an_older_decision_takes_no_answer_back() -> Outcome {
    let proposed = "1: coffee; why: the tea is out";
    for (state, why) in [
        (Some(DifferenceState::Refused), "says so already"),
        (Some(DifferenceState::Waits), "says so already"),
        (None, "is not known here"),
        (Some(DifferenceState::NotAsked), ""),
    ] {
        let shop = Shop::open()?;
        let older = shop.rules(1, COFFEE)?;
        let said = message(9, "Pour the tea.")?;
        let order = shop.order(TASK, &said, &["T-0001/Tea=Pour the tea."], |d| d)?;
        let id = shop.says(order, &otherwise(&[proposed])?, &[])?.otherwise[0].id;
        let told = state
            .map(|state| -> DifferenceStates { [(id, state)].into_iter().collect() });
        let by_older = Says {
            dropped: vec!["d1".parse()?],
            ..otherwise(&[&format!("{proposed}; by {older}={WILL_DO}")])?
        };
        let given = shop.says_where(told.as_ref(), order, &by_older, [&["Tea"], &[]]);
        match given {
            Ok(_) => assert_eq!(why, "", "{state:?}"),
            Err(refused) => {
                let refused = refused.to_string();
                assert!(!why.is_empty() && refused.contains(why), "{refused}");
            }
        }
    }

    let shop = Shop::open()?;
    let older = shop.rules(1, COFFEE)?;
    let id = shop.differs(&format!("{older}={WILL_DO}"))?;
    shop.fits(id, "bob", Some("that was for guests"))?;
    let again = Says {
        dropped: vec!["d1".parse()?],
        ..otherwise(&[&format!(
            "1: coffee; why: it is late; by {older}=Coffee; fits: it is a cup"
        )])?
    };
    let refused = shop.refused(id.order, &again, &["Tea"])?;
    assert!(refused.contains("a second person doubts it"), "{refused}");
    Ok(())
}

/// Breaks: take whoever reads a mark in the place of a part for one who reads all; or keep out who may read the part.
#[test]
fn a_part_that_is_kept_leaves_no_second_person_without_it() -> Outcome {
    let shop = Shop::open()?;
    let said = Message {
        kept: vec![Kept {
            task: "T-0008".parse()?,
            words: "The key is under the cup.".to_owned(),
        }],
        ..message(1, "Coffee will do. The key is under the cup.")?
    };
    let older = shop.order(TASK, &said, &[], company()?)?;
    let id = shop.differs(&format!("{older}={WILL_DO}"))?;
    shop.said_by("local_team-lead")?;
    assert_eq!(shop.seconds(id, &["Tea"])?, ["local_keeper"]);
    Ok(())
}
