//! The word on an order: which sentences have no place, and on which rows a difference stands.

use std::{
    error::Error,
    fs,
    slice,
};

use co_core::{
    Build,
    DecisionId,
    DifferenceId,
};
use co_fixtures::tasks::{
    TaskFolder,
    session,
    step,
};
use co_ledger::{
    Signature,
    decisions::{
        Decision,
        DifferencePlans,
        DifferenceStand,
        DifferenceState,
        DifferenceStates,
        Draft,
        Ends,
        Kept,
        Ledger,
        Level,
        Message,
        Moment,
        Named,
        NotBuilt,
        Numbers,
        OpenSentence,
        OrderWords,
        Otherwise,
        Part,
        Reach,
        Reader,
        RowText,
        Says,
        Wanted,
        WordFor,
        WordGiven,
        WordOn,
    },
};
use co_store::{
    OrderWord as _,
    WordLack,
    stamp::UtcDay as _,
    task::{
        Step,
        Tasks as _,
    },
};

use crate::decisions::approvals;

pub(crate) type Outcome<T = ()> = Result<T, Box<dyn Error>>;

pub(crate) const TASK: &str = "T-0001";
const PLAN: &str = "| task | owner | feature | what | gives | state |\n|---|---|---|---|---|---|\n\
                    | Tea | free (developer) | Tea | pours it | tea | open |\n\
                    | Pot | free (developer) | Tea | holds it | a pot | open |\n\
                    | Cake | free (developer) | Cake | bakes it | cake | open |\n";

/// A company with T-0001, whose rows are [`PLAN`], and T-0008, whose texts stay with its members.
pub(crate) struct Shop(pub(crate) TaskFolder);

/// The message `n` with `text`.
pub(crate) fn message(n: u32, text: &str) -> Outcome<Message> {
    Ok(Message {
        id: format!("0a1b2c3d-0000-4000-8000-{n:012}").parse()?,
        session: "5e6f7a8b-9c0d-4e1f-8a2b-3c4d5e6f7a8b".to_owned(),
        at: format!("2026-12-17T09:{n:02}:00+00:00").parse()?,
        text: text.to_owned(),
        kept: Vec::new(),
    })
}

impl Shop {
    pub(crate) fn open() -> Outcome<Shop> {
        let folder = TaskFolder::open();
        folder.staffed();
        folder.create_up_to("T-0008", "Sealed", &session("local_keeper"));
        let shop = Shop(folder);
        shop.plans(PLAN)?;
        Ok(shop)
    }

    pub(crate) fn plans(&self, text: &str) -> Outcome {
        Ok(fs::write(self.0.root().join(TASK).join("plan.md"), text)?)
    }

    /// Records an order of `task` on all of `message` for the features of `parts`, each with its words.
    pub(crate) fn order(
        &self,
        task: &str,
        message: &Message,
        parts: &[&str],
        with: impl FnOnce(Draft) -> Draft,
    ) -> Outcome<DecisionId> {
        let parts: Vec<Part> = parts
            .iter()
            .map(|part| part.parse())
            .collect::<Result<_, _>>()?;
        let features = parts.iter().map(|part| part.feature.clone()).collect();
        let draft = Draft {
            said: message.at.into(),
            words: message.own(),
            settles: "what is wanted".to_owned(),
            task: Some(task.to_owned()),
            source: "chat:1".parse()?,
            supersedes: None,
            reach: Some(Reach::of(
                Level::Task {
                    task: task.parse()?,
                    rows: Vec::new(),
                },
                Ends::Task,
            )?),
            keeps: None,
            wanted: Some(Wanted::Features(features)),
            word: None,
            message: Some(message.id.clone()),
            question: None,
            owes_word: true,
        };
        let store = self.0.store();
        let checked = with(draft).checked(&approvals(), store)?;
        let checked = checked.answering(&message.own(), &parts)?;
        let ledger = self.ledger()?;
        let (decision, line) =
            ledger.add(checked, "2026-12-17T10:00:00+00:00".parse()?)?;
        let lines: Vec<_> = ledger.keep(message).into_iter().chain([line]).collect();
        store.write(|write| write.add_rows(&lines, "a decision"))?;
        Ok(decision.id)
    }

    pub(crate) fn ledger(&self) -> Outcome<Ledger> {
        Ok(Ledger::of(self.0.store())?)
    }

    /// Records `says` on `order`, for the rows of T-0001 named `rows`.
    pub(crate) fn says(
        &self,
        order: DecisionId,
        says: &Says,
        rows: &[&str],
    ) -> Outcome<WordGiven> {
        self.says_beside(order, says, rows, &[])
    }

    /// The same, a word on the order itself being written with the rows named `built`.
    fn says_beside(
        &self,
        order: DecisionId,
        says: &Says,
        rows: &[&str],
        built: &[&str],
    ) -> Outcome<WordGiven> {
        let none = DifferenceStates::default();
        self.says_where(Some(&none), order, says, [rows, built])
    }

    /// The same, where the differences stand as `told`.
    pub(crate) fn says_where(
        &self,
        told: Option<&DifferenceStates>,
        order: DecisionId,
        says: &Says,
        [rows, built]: [&[&str]; 2],
    ) -> Outcome<WordGiven> {
        let store = self.0.store();
        let ledger = self.ledger()?;
        let held = ledger.recorded(order).ok_or("no order")?;
        let typed = ledger.typed(held, store)?;
        let texts = |rows: &[&str]| -> Outcome<Vec<RowText>> {
            rows.iter().map(|row| self.row(row)).collect()
        };
        let (rows, built) = (texts(rows)?, texts(built)?);
        let signature = Signature {
            by: "ada",
            at: "2026-12-17T11:00:00+00:00".parse()?,
        };
        let tasks = store.tasks()?.tasks;
        let held_by = ledger.differences(order);
        let plans = DifferencePlans::of(&ledger, &tasks, |id| store.plan(id), held_by)?;
        let part = match rows.as_slice() {
            [] => WordFor::Order {
                built: &built,
                plans: &plans,
            },
            rows => WordFor::Rows(rows),
        };
        let word = ledger.word(
            WordOn {
                order: held,
                typed: &typed,
                part,
                told,
            },
            says,
            signature,
            &approvals(),
        )?;
        let lines = word.with_rows(&ledger, &built);
        let lines: Vec<_> = lines.iter().map(WordGiven::line).collect();
        store.write(|write| write.add_rows(&lines, "a word"))?;
        Ok(word)
    }

    /// Why `says` is refused on `order` for `rows`.
    pub(crate) fn refused(
        &self,
        order: DecisionId,
        says: &Says,
        rows: &[&str],
    ) -> Outcome<String> {
        match self.says(order, says, rows) {
            Ok(word) => Err(format!("it stands: {word:?}").into()),
            Err(why) => Ok(why.to_string()),
        }
    }

    pub(crate) fn row(&self, id: &str) -> Outcome<RowText> {
        let plan = self.0.store().plan(TASK)?;
        let row = plan.every().iter().find(|row| row.id() == id);
        Ok(RowText::of(&TASK.parse()?, row.ok_or("no such row")?))
    }

    /// The sentences of `order` without a place, each as `<number> <words>`, with `…` behind one that a further decision takes.
    pub(crate) fn open_of(
        &self,
        order: DecisionId,
        states: &DifferenceStates,
    ) -> Outcome<Vec<String>> {
        let ledger = self.ledger()?;
        let held = ledger.recorded(order).ok_or("no order")?;
        let typed = ledger.typed(held, self.0.store())?;
        let open = ledger.open_sentences(held, &typed, &[], |id| {
            DifferenceStand::Asked(states.of(id))
        });
        let lines = open.iter().map(|one| {
            let follows = if one.follows { "…" } else { "" };
            format!("{} {}{follows}", one.number, one.text)
        });
        Ok(lines.collect())
    }

    /// Whether the owner's answer on `difference` still matters.
    pub(crate) fn is_needed(&self, difference: DifferenceId) -> Outcome<bool> {
        let (store, ledger) = (self.0.store(), self.ledger()?);
        let held = ledger.difference(difference).ok_or("no difference")?;
        let tasks = store.tasks()?.tasks;
        let plans = DifferencePlans::of(&ledger, &tasks, |id| store.plan(id), [held])?;
        let moment = Moment::at(store, store.now().utc_day());
        Ok(ledger.is_needed(held, &plans, &moment))
    }

    /// Asks for `parts` of `order` in place of what it asked for.
    pub(crate) fn asks_for(
        &self,
        order: DecisionId,
        said: &Message,
        parts: &[&str],
    ) -> Outcome {
        let parts: Vec<Part> = parts
            .iter()
            .map(|part| part.parse())
            .collect::<Result<_, _>>()?;
        let features: Vec<_> = parts.iter().map(|part| part.feature.clone()).collect();
        let signature = Signature {
            by: "ada",
            at: "2026-12-17T12:00:00+00:00".parse()?,
        };
        let wanted = (Wanted::from(features), parts.as_slice());
        let (_, line) = self.ledger()?.want(order, wanted, &said.own(), signature)?;
        self.0
            .store()
            .write(|write| write.add_rows(slice::from_ref(&line), "what it asks for"))?;
        Ok(())
    }

    /// What `row` lacks where the differences stand as `states` tells.
    pub(crate) fn lacks(
        &self,
        row: &str,
        states: Option<&DifferenceStates>,
    ) -> Outcome<Vec<WordLack>> {
        let store = self.0.store();
        let words = OrderWords::read(true, self.0.build(), store, store.now())?;
        let mut lacks = words.lacks(TASK, &*store.plan(TASK)?, states);
        Ok(lacks.remove(row).unwrap_or_default())
    }

    /// The differences from `order` that stand on `row`.
    fn standing(&self, order: DecisionId, row: &str) -> Outcome<Vec<String>> {
        let ledger = self.ledger()?;
        let standing = ledger.standing_on(order, &self.row(row)?);
        Ok(standing.iter().map(|one| one.id.to_string()).collect())
    }
}

pub(crate) fn otherwise(what: &[&str]) -> Outcome<Says> {
    Ok(Says {
        otherwise: what
            .iter()
            .map(|one| one.parse())
            .collect::<Result<_, _>>()?,
        ..Says::default()
    })
}

fn drops(what: &str) -> Outcome<Says> {
    Ok(Says {
        dropped: vec![what.parse()?],
        ..Says::default()
    })
}

/// Breaks: let a feature that takes half a sentence take all of it; leave out a short piece such as `not today`; give a
/// pasted block a number; or ask for a place again for a sentence that stands twice.
#[test]
fn what_the_features_leave_needs_a_place() -> Outcome {
    let shop = Shop::open()?;
    let said = message(1, "Pour the tea, not today. Be kind. Bake. Be kind.")?;
    let order = shop.order(
        TASK,
        &said,
        &["T-0001/Tea=Pour the tea", "T-0001/Cake=Bake"],
        |d| d,
    )?;
    let none = DifferenceStates::default();
    assert_eq!(
        shop.open_of(order, &none)?,
        ["1 not today.", "2 Be kind.", "4 Be kind."]
    );
    let says = Says {
        settled: vec!["1".parse()?],
        no_wish: "2".parse()?,
        ..Says::default()
    };
    shop.says(order, &says, &[])?;
    assert!(
        shop.open_of(order, &none)?.is_empty(),
        "the same words twice"
    );

    for (wrong, why) in [
        ("9", "has no sentence 9: it has 4"),
        ("1", "gets two places"),
    ] {
        let says = Says {
            follows: wrong.parse()?,
            ..says.clone()
        };
        let refused = shop.refused(order, &says, &[])?;
        assert!(refused.contains(why), "{refused}");
    }
    Ok(())
}

/// Breaks: let the place of a leftover cover the whole sentence once its feature is gone; or ask again while only that is left.
#[test]
fn a_place_covers_what_was_left_when_it_was_given() -> Outcome {
    let shop = Shop::open()?;
    let none = DifferenceStates::default();
    let said = message(1, "Pour the tea, please. Bake.")?;
    let both = ["T-0001/Tea=Pour the tea", "T-0001/Cake=Bake."];
    let order = shop.order(TASK, &said, &both, |d| d)?;
    let please = Says {
        no_wish: "1".parse()?,
        ..Says::default()
    };
    shop.says(order, &please, &[])?;
    assert!(shop.open_of(order, &none)?.is_empty());
    shop.asks_for(order, &said, &both[1..])?;
    assert_eq!(shop.open_of(order, &none)?, ["1 Pour the tea, please."]);
    Ok(())
}

/// Breaks: take the number of a list for a sentence, or for what a feature leaves of one; or take a number that ends a sentence for that
/// of a list.
#[test]
fn a_list_is_numbered_as_it_was_typed() -> Outcome {
    let shop = Shop::open()?;
    let said = message(1, "1. Pour the tea.\n2. Sing.\nOpen at 5. Dance.")?;
    let order = shop.order(TASK, &said, &["T-0001/Tea=Pour the tea."], |d| d)?;
    assert_eq!(
        shop.open_of(order, &DifferenceStates::default())?,
        ["2 2. Sing.", "3 Open at 5.", "4 Dance."]
    );
    let said = message(2, "How many cups? Pour the tea.\n30.")?;
    let order = shop.order(TASK, &said, &["T-0001/Tea=Pour the tea."], |d| d)?;
    assert_eq!(
        shop.open_of(order, &DifferenceStates::default())?,
        ["1 How many cups?", "3 30."],
        "an answer that is a number alone"
    );
    Ok(())
}

/// Breaks: read the features of a difference on the day it was given; keep one for a feature that the order asks for no more; say
/// `nothing` on an order with one; or refuse its name there.
#[test]
fn a_difference_follows_the_features_of_its_order() -> Outcome {
    let shop = Shop::open()?;
    let said = message(1, "Pour the tea. Bake the cake.")?;
    let (tea, cake) = ("T-0001/Tea=Pour the tea.", "T-0001/Cake=Bake the cake.");
    let order = shop.order(TASK, &said, &[tea, cake], |d| d)?;
    let says = otherwise(&[
        "1: coffee is poured; why: the tea is out",
        "Cake: it is fried; why: the oven is cold",
    ])?;
    let word = shop.says(order, &says, &[])?;
    let [d1, d2] = word.otherwise.as_slice() else {
        return Err("two differences".into());
    };
    let refused = shop.refused(order, &otherwise(&["nothing"])?, &[])?;
    assert!(refused.contains("P-0001/d1, P-0001/d2 stand"), "{refused}");
    shop.says(order, &otherwise(&["d1", "d2"])?, &[])?;

    shop.asks_for(order, &said, &["T-0001/Cake=Pour the tea."])?;
    assert_eq!(shop.standing(order, "Cake")?, ["P-0001/d1", "P-0001/d2"]);
    assert!(shop.standing(order, "Tea")?.is_empty());
    shop.asks_for(order, &said, &[tea])?;
    assert_eq!(shop.standing(order, "Tea")?, ["P-0001/d1"]);
    assert!(shop.standing(order, "Cake")?.is_empty());
    assert!(shop.is_needed(d1.id)? && !shop.is_needed(d2.id)?);

    shop.asks_for(order, &said, &[])?;
    assert!(!shop.is_needed(d1.id)?, "the order asks for nothing now");
    shop.asks_for(order, &said, &[tea])?;
    assert!(shop.is_needed(d1.id)?);

    let done = step(Step::Done, "finished: shipped");
    shop.0.append(TASK, &session("local_manager"), done, None)?;
    assert!(!shop.is_needed(d1.id)?, "the order is over with its task");
    Ok(())
}

/// Breaks: read places by decision in place of by message; let one that a further decision takes count as placed; or join two
/// messages that one line cites.
#[test]
fn the_decisions_on_one_message_share_its_places() -> Outcome {
    let shop = Shop::open()?;
    let said = message(1, "Pour the tea. Bake the cake.")?;
    let none = DifferenceStates::default();
    let first = shop.order(TASK, &said, &["T-0001/Tea=Pour the tea."], |d| d)?;
    let follows = Says {
        follows: "2".parse()?,
        ..Says::default()
    };
    shop.says(first, &follows, &[])?;
    assert_eq!(shop.open_of(first, &none)?, ["2 Bake the cake.…"]);

    let other = message(2, "Pour the tea. Bake the cake.")?;
    shop.order(TASK, &other, &["T-0001/Cake=Bake the cake."], |d| d)?;
    assert_eq!(shop.open_of(first, &none)?, ["2 Bake the cake.…"]);

    let second = shop.order(TASK, &said, &["T-0001/Cake=Bake the cake."], |d| d)?;
    for order in [first, second] {
        assert!(shop.open_of(order, &none)?.is_empty(), "{order}");
    }
    Ok(())
}

/// Breaks: let the word for a row pass over a difference that somebody else gave for its feature; let one row's drop end it for
/// another; take a dropped one for standing; or take one in the same words twice.
#[test]
fn a_difference_stands_on_each_row_until_that_row_drops_it() -> Outcome {
    let shop = Shop::open()?;
    let said = message(1, "Pour the tea. Bake the cake.")?;
    let parts = ["T-0001/Tea=Pour the tea.", "T-0001/Cake=Bake the cake."];
    let order = shop.order(TASK, &said, &parts, |d| d)?;
    let coffee = otherwise(&["1: coffee is poured; why: the tea is out"])?;
    let d1 = shop.says(order, &coffee, &[])?.otherwise[0].id;
    for (row, stands) in [
        ("Tea", vec!["P-0001/d1"]),
        ("Pot", vec!["P-0001/d1"]),
        ("Cake", vec![]),
    ] {
        assert_eq!(shop.standing(order, row)?, stands, "{row}");
    }

    let refused = shop.refused(order, &otherwise(&["nothing"])?, &["Tea"])?;
    assert!(refused.contains("P-0001/d1 stand on its rows"), "{refused}");
    let refused = shop.refused(order, &coffee, &[])?;
    assert!(refused.contains("P-0001/d1 says so already"), "{refused}");
    let refused = shop.refused(order, &otherwise(&["nothing", "d1"])?, &["Tea"])?;
    assert!(refused.contains("stands alone"), "{refused}");

    shop.says_beside(order, &drops("d1")?, &[], &["Pot"])?;
    assert!(shop.standing(order, "Pot")?.is_empty());
    assert_eq!(shop.standing(order, "Tea")?, ["P-0001/d1"], "another row");
    shop.says(order, &otherwise(&["d1"])?, &["Pot"])?;
    shop.says(order, &drops("d1")?, &["Tea"])?;
    assert!(shop.standing(order, "Tea")?.is_empty());
    assert_eq!(shop.standing(order, "Pot")?, ["P-0001/d1"]);
    assert!(shop.is_needed(d1)?, "Pot holds it");
    let refused = shop.refused(order, &drops("d1")?, &["Tea"])?;
    assert!(refused.contains("stands on none of the rows"), "{refused}");
    shop.says(order, &otherwise(&["nothing"])?, &["Tea"])?;

    let (nothing, drop) = (otherwise(&["nothing"])?, drops("d1")?);
    for says in [&nothing, &drop] {
        let refused = shop.refused(order, says, &[])?;
        assert!(refused.contains("P-0001/d1"), "Pot holds it: {refused}");
    }
    shop.says(order, &drop, &["Pot"])?;
    assert!(!shop.is_needed(d1)?, "each row dropped it");
    shop.says(order, &nothing, &[])?;
    Ok(())
}

/// Breaks: hold a row to come to a difference that the order dropped; or let it stand on no row once the order names it again.
#[test]
fn a_difference_dropped_on_its_order_is_on_no_row_to_come() -> Outcome {
    let shop = Shop::open()?;
    let said = message(1, "Pour the tea. Sing.")?;
    let parts = ["T-0001/Tea=Pour the tea.", "T-0001/Song=Sing."];
    let order = shop.order(TASK, &said, &parts, |d| d)?;
    let hums = otherwise(&["Song: it hums; why: it is late"])?;
    let d1 = shop.says(order, &hums, &[])?.otherwise[0].id;
    let nothing = otherwise(&["nothing"])?;
    let refused = shop.refused(order, &nothing, &[])?;
    assert!(refused.contains("P-0001/d1"), "a row is to come: {refused}");

    shop.says(order, &drops("d1")?, &[])?;
    assert!(!shop.is_needed(d1)?, "nobody builds it so");
    shop.says(order, &nothing, &[])?;
    shop.says(order, &otherwise(&["d1"])?, &[])?;
    assert!(shop.is_needed(d1)?, "it is said again");
    Ok(())
}

/// Breaks: count a row that is done as one that holds it; or give up the question of a feature that no row builds yet, or of a wish
/// without work that keeps its place.
#[test]
fn a_question_is_needed_while_something_rests_on_it() -> Outcome {
    let shop = Shop::open()?;
    let said = message(1, "Pour the tea. Sing. Dance.")?;
    let parts = ["T-0001/Tea=Pour the tea.", "T-0001/Song=Sing."];
    let order = shop.order(TASK, &said, &parts, |d| d)?;
    let says = Says {
        not_built: vec!["3: nobody can".parse()?],
        ..otherwise(&[
            "Tea: coffee is poured; why: the tea is out",
            "Song: it hums; why: it is late",
        ])?
    };
    let word = shop.says(order, &says, &[])?;
    let [dance, tea, song] = word.otherwise.as_slice() else {
        return Err("three differences".into());
    };
    for one in [dance, tea, song] {
        assert!(shop.is_needed(one.id)?, "{one}");
    }

    shop.plans(
        &PLAN
            .replace("| tea | open |", "| tea | done |")
            .replace("| a pot | open |", "| a pot | dropped |"),
    )?;
    assert!(!shop.is_needed(tea.id)?, "its rows are over");
    assert!(shop.is_needed(song.id)?, "its row is still to come");

    let refused: DifferenceStates =
        [(dance.id, DifferenceState::Refused)].into_iter().collect();
    assert!(
        shop.open_of(order, &DifferenceStates::default())?
            .is_empty()
    );
    assert_eq!(
        shop.open_of(order, &refused)?,
        ["3 Dance."],
        "the owner wants it"
    );
    for says in [
        Says {
            settled: vec!["3".parse()?],
            ..Says::default()
        },
        Says {
            no_wish: "3".parse()?,
            ..Says::default()
        },
        Says {
            follows: "3".parse()?,
            ..Says::default()
        },
    ] {
        let why = shop.refused(order, &says, &[])?;
        assert!(why.contains("P-0001/d1 asks"), "{why}");
    }
    let parts = ["T-0001/Tea=Pour the tea.", "T-0001/Song=Sing. Dance."];
    shop.asks_for(order, &said, &parts)?;
    assert!(!shop.is_needed(dance.id)?, "a feature builds it");
    Ok(())
}

/// Breaks: ask of an order that was recorded before the word was; take a word for a row whose text changed since; or ask anew for
/// another owner.
#[test]
fn a_row_needs_a_word_on_the_text_it_has_now() -> Outcome {
    let shop = Shop::open()?;
    let old = |draft| Draft {
        owes_word: false,
        ..draft
    };
    let parts = ["T-0001/Tea=Pour the tea."];
    shop.order(TASK, &message(1, "Pour the tea.")?, &parts, old)?;
    let order = shop.order(TASK, &message(2, "Pour the tea.")?, &parts, |d| d)?;
    let unsaid = || -> Outcome<Vec<DecisionId>> {
        let (store, ledger) = (shop.0.store(), shop.ledger()?);
        let moment = Moment::at(store, store.now().utc_day());
        let orders = ledger.unsaid_on(&shop.row("Tea")?, &moment);
        Ok(orders.iter().map(|order: &&Decision| order.id).collect())
    };
    assert_eq!(unsaid()?, [order]);
    shop.says(order, &otherwise(&["nothing"])?, &["Tea"])?;
    assert!(unsaid()?.is_empty());
    shop.plans(&PLAN.replacen("free (developer)", "dev-1", 1))?;
    assert!(unsaid()?.is_empty(), "another owner");
    shop.plans(&PLAN.replace("pours it", "pours it cold"))?;
    assert_eq!(unsaid()?, [order]);
    Ok(())
}

/// Breaks: let a row begin with a sentence of its order open, without a word on its text, or before the owner agreed to what it does
/// otherwise; take an answer that nobody told for one; or keep a row for an order that owes no word, for one on the whole task that
/// does not name it, or for a difference on another feature.
#[test]
fn a_row_lacks_what_its_order_leaves_open() -> Outcome {
    let shop = Shop::open()?;
    let none = DifferenceStates::default();
    let old = |draft| Draft {
        owes_word: false,
        ..draft
    };
    shop.order(
        TASK,
        &message(1, "Bake. Sing.")?,
        &["T-0001/Cake=Bake."],
        old,
    )?;
    shop.order(TASK, &message(2, "Be kind to all.")?, &[], |d| d)?;
    for row in ["Tea", "Cake"] {
        assert!(shop.lacks(row, Some(&none))?.is_empty(), "{row}");
    }

    let said = message(3, "Pour the tea. Bake the cake. Sing.")?;
    let parts = ["T-0001/Tea=Pour the tea.", "T-0001/Cake=Bake the cake."];
    let order = shop.order(TASK, &said, &parts, |d| d)?;
    let (place, word) = (WordLack::Place(order), WordLack::Word(order));
    assert_eq!(
        shop.lacks("Tea", Some(&none))?,
        [place.clone(), word.clone()]
    );
    shop.says(order, &otherwise(&["nothing"])?, &["Tea", "Cake"])?;
    assert_eq!(shop.lacks("Tea", Some(&none))?, slice::from_ref(&place));
    let follows = Says {
        follows: "3".parse()?,
        ..Says::default()
    };
    shop.says(order, &follows, &[])?;
    assert_eq!(
        shop.lacks("Tea", Some(&none))?,
        [place],
        "it is still to come"
    );
    let settled = Says {
        settled: vec!["3".parse()?],
        ..Says::default()
    };
    shop.says(order, &settled, &[])?;
    assert!(shop.lacks("Tea", Some(&none))?.is_empty());

    let coffee = otherwise(&["Tea: coffee is poured; why: the tea is out"])?;
    let d1 = shop.says(order, &coffee, &[])?.otherwise[0].id;
    let stands = |state| -> DifferenceStates { [(d1, state)].into_iter().collect() };
    assert_eq!(shop.lacks("Tea", None)?, [WordLack::Difference(d1, None)]);
    for state in [
        DifferenceState::NotAsked,
        DifferenceState::Waits,
        DifferenceState::Refused,
    ] {
        let lacks = shop.lacks("Tea", Some(&stands(state)))?;
        assert_eq!(
            lacks,
            [WordLack::Difference(
                d1,
                Some(DifferenceStand::Asked(state))
            )]
        );
        assert!(shop.lacks("Cake", Some(&stands(state)))?.is_empty());
    }
    let agreed = stands(DifferenceState::Agreed);
    assert!(shop.lacks("Tea", Some(&agreed))?.is_empty());

    shop.says(order, &drops("d1")?, &["Tea"])?;
    let refused = stands(DifferenceState::Refused);
    assert!(
        shop.lacks("Tea", Some(&refused))?.is_empty(),
        "built as said"
    );
    shop.plans(&PLAN.replace("pours it", "pours it cold"))?;
    assert_eq!(shop.lacks("Tea", Some(&agreed))?, [word]);
    Ok(())
}

/// Break: show a difference from a message that stays with a closed task's members to anybody else.
#[test]
fn a_difference_from_a_closed_tasks_order_stays_with_its_members() -> Outcome {
    let shop = Shop::open()?;
    let said = message(1, "Hide the key. Sing.")?;
    let order = shop.order("T-0008", &said, &["T-0008/Key=Hide the key."], |d| d)?;
    let says = Says {
        no_wish: "2".parse()?,
        ..otherwise(&["1: it lies open; why: nobody comes"])?
    };
    let id = shop.says(order, &says, &[])?.otherwise[0].id;
    let (store, ledger) = (shop.0.store(), shop.ledger()?);
    let held = ledger.difference(id).ok_or("no difference")?;
    for (key, shown) in [("keeper", true), ("developer", false)] {
        let session = session(&format!("local_{key}"));
        let closed = Build::compiled().closed_tasks()?;
        let reader = Reader::member(store.reading(), &session, closed);
        assert_eq!(
            ledger.shows_difference(held, store, &reader),
            shown,
            "{key}"
        );
        let line = ledger.difference_for(held, store, &reader);
        assert_eq!(line.contains("nobody comes"), shown, "{line}");
        assert!(line.contains(&id.to_string()), "{line}");
    }
    Ok(())
}

/// Breaks: tell the words that a message keeps for a closed task's members in a place, in a leftover or in a question about a
/// difference from them; or hide those of another sentence.
#[test]
fn marked_words_stay_with_their_members_wherever_a_word_tells_them() -> Outcome {
    let shop = Shop::open()?;
    let text = "Pour the tea. Hide the key.";
    let said = Message {
        kept: Kept::of(&"T-0008".parse()?, "Hide the key", text)
            .into_iter()
            .collect(),
        ..message(1, text)?
    };
    let order = shop.order(TASK, &said, &["T-0001/Tea=Pour the tea."], |d| d)?;
    let says = Says {
        no_wish: "2".parse()?,
        ..otherwise(&[
            "2: it lies open; why: nobody comes",
            "1: coffee; why: the tea is out",
        ])?
    };
    let word = shop.says(order, &says, &[])?;
    let (store, ledger) = (shop.0.store(), shop.ledger()?);
    let held = ledger.recorded(order).ok_or("no order")?;
    let closed = Build::compiled().closed_tasks()?;
    let open = OpenSentence {
        number: 2,
        whole: "Hide the key.",
        text: "the key",
        follows: false,
        unsettled: None,
    };
    for (key, shows) in [("keeper", true), ("developer", false)] {
        let session = session(&format!("local_{key}"));
        let reader = Reader::member(store.reading(), &session, closed.clone());
        let typed = ledger.typed_for(held, store, &reader);
        let places = word.without_work(&typed).concat();
        assert_eq!(places.contains("key"), shows, "{places}");
        assert_eq!(typed.open(&open).contains("key"), shows);
        assert_eq!(typed.shown("Pour the tea."), "Pour the tea.");
    }
    let [key, tea] = word.otherwise.as_slice() else {
        return Err("two differences".into());
    };
    let kept = ledger.kept_about(key, "May it lie open?", store, closed.clone());
    let [Kept { task, words }] = kept.as_slice() else {
        return Err(format!("{kept:?}").into());
    };
    assert_eq!(
        (task.as_str(), words.as_str()),
        ("T-0008", "May it lie open?")
    );
    assert!(ledger.kept_about(tea, "Coffee?", store, closed).is_empty());
    Ok(())
}

/// Breaks: take a range turned round, a difference without its why, or one without a number; or lose the order before it.
#[test]
fn what_a_command_gives_reads_back() -> Outcome {
    assert_eq!("5-7, 2".parse::<Numbers>()?.to_string(), "2,5,6,7");
    for wrong in ["", "0", "7-5", "a", "1-99999999"] {
        assert!(wrong.parse::<Numbers>().is_err(), "{wrong}");
    }
    for said in [
        "nothing",
        "d2",
        "P-0001/nothing",
        "P-0001/d2",
        "2: tea; why: late",
        "T-0002/Files: a list; why: it is short",
        "P-0001/Talk: a: b; why: c",
    ] {
        assert_eq!(said.parse::<Otherwise>()?.to_string(), said);
    }
    for wrong in [
        "",
        "none",
        "2: tea",
        ": tea; why: late",
        "2: ; why: late",
        "2: tea; why: ",
    ] {
        assert!(wrong.parse::<Otherwise>().is_err(), "{wrong}");
    }
    assert!("d0".parse::<Named>().is_err());
    assert!("4:".parse::<NotBuilt>().is_err());
    assert_eq!(
        "P-0001/d3".parse::<DifferenceId>()?.to_string(),
        "P-0001/d3"
    );
    for wrong in ["P-0001/3", "P-0001/d0", "P-0001/d03", "d1"] {
        assert!(wrong.parse::<DifferenceId>().is_err(), "{wrong}");
    }
    Ok(())
}

/// Breaks: give a part that names no order to one of several; or let `nothing` stand for an order on which something else is said.
#[test]
fn a_word_on_several_orders_names_each() -> Outcome {
    let (one, two): (DecisionId, DecisionId) = ("P-0001".parse()?, "P-0002".parse()?);
    let all = [one, two];
    let both = otherwise(&["nothing", "P-0002/2: tea; why: late"])?;
    assert_eq!(both.of(one, &all)?, otherwise(&["nothing"])?);
    assert_eq!(
        both.of(two, &all)?,
        otherwise(&["P-0002/2: tea; why: late"])?
    );
    let bare = otherwise(&["2: tea; why: late"])?;
    let refused = bare.of(one, &all).expect_err("whose?").to_string();
    assert!(
        refused.contains("several orders, P-0001, P-0002"),
        "{refused}"
    );
    assert_eq!(bare.of(one, &[one])?, bare);
    assert!(both.of(one, &[one]).is_err(), "P-0002 is none of them");
    Ok(())
}
