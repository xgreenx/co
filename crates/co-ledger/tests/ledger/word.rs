//! The word on an order: which sentences have no place, and on which rows a difference stands.

use std::{
    error::Error,
    fs,
};

use co_core::{
    Build,
    DecisionId,
    DifferenceId,
};
use co_fixtures::tasks::{
    TaskFolder,
    session,
};
use co_ledger::{
    Signature,
    decisions::{
        Decision,
        DifferencePlans,
        DifferenceState,
        DifferenceStates,
        Draft,
        Ends,
        Ledger,
        Level,
        Message,
        Moment,
        Named,
        NotBuilt,
        Numbers,
        OrderWords,
        Otherwise,
        Part,
        Reach,
        Reader,
        RowText,
        Says,
        Wanted,
        WordGiven,
        WordOn,
    },
};
use co_store::{
    OrderWord as _,
    WordLack,
    stamp::UtcDay as _,
    task::Tasks as _,
};

use crate::decisions::approvals;

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

const TASK: &str = "T-0001";
const PLAN: &str = "| task | owner | feature | what | gives | state |\n|---|---|---|---|---|---|\n\
                    | Tea | free (developer) | Tea | pours it | tea | open |\n\
                    | Pot | free (developer) | Tea | holds it | a pot | open |\n\
                    | Cake | free (developer) | Cake | bakes it | cake | open |\n";

/// A company with T-0001, whose rows are [`PLAN`], and T-0008, whose texts stay with its members.
struct Shop(TaskFolder);

/// The message `n` with `text`.
fn message(n: u32, text: &str) -> Outcome<Message> {
    Ok(Message {
        id: format!("0a1b2c3d-0000-4000-8000-{n:012}").parse()?,
        session: "5e6f7a8b-9c0d-4e1f-8a2b-3c4d5e6f7a8b".to_owned(),
        at: format!("2026-12-17T09:{n:02}:00+00:00").parse()?,
        text: text.to_owned(),
        kept: Vec::new(),
    })
}

impl Shop {
    fn open() -> Outcome<Shop> {
        let folder = TaskFolder::open();
        folder.staffed();
        folder.create_up_to("T-0008", "Sealed", &session("local_keeper"));
        let shop = Shop(folder);
        shop.plans(PLAN)?;
        Ok(shop)
    }

    fn plans(&self, text: &str) -> Outcome {
        Ok(fs::write(self.0.root().join(TASK).join("plan.md"), text)?)
    }

    /// Records an order of `task` on all of `message` for the features of `parts`, each with its words.
    fn order(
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

    fn ledger(&self) -> Outcome<Ledger> {
        Ok(Ledger::of(self.0.store())?)
    }

    /// Records `says` on `order`, for the rows of T-0001 named `rows`.
    fn says(&self, order: DecisionId, says: &Says, rows: &[&str]) -> Outcome<WordGiven> {
        let store = self.0.store();
        let ledger = self.ledger()?;
        let held = ledger.recorded(order).ok_or("no order")?;
        let typed = ledger.typed(held, store)?;
        let rows: Vec<RowText> = rows
            .iter()
            .map(|row| self.row(row))
            .collect::<Result<_, _>>()?;
        let signature = Signature {
            by: "ada",
            at: "2026-12-17T11:00:00+00:00".parse()?,
        };
        let word = ledger.word(
            WordOn {
                order: held,
                typed: &typed,
                rows: &rows,
            },
            says,
            signature,
            &approvals(),
        )?;
        store.write(|write| write.add_rows(&[word.line()], "a word"))?;
        Ok(word)
    }

    /// Why `says` is refused on `order` for `rows`.
    fn refused(&self, order: DecisionId, says: &Says, rows: &[&str]) -> Outcome<String> {
        match self.says(order, says, rows) {
            Ok(word) => Err(format!("it stands: {word:?}").into()),
            Err(why) => Ok(why.to_string()),
        }
    }

    fn row(&self, id: &str) -> Outcome<RowText> {
        let plan = self.0.store().plan(TASK)?;
        let row = plan.every().iter().find(|row| row.id() == id);
        Ok(RowText::of(&TASK.parse()?, row.ok_or("no such row")?))
    }

    /// The sentences of `order` without a place, each as `<number> <words>`, with `…` behind one that a further decision takes.
    fn open_of(
        &self,
        order: DecisionId,
        states: &DifferenceStates,
    ) -> Outcome<Vec<String>> {
        let ledger = self.ledger()?;
        let held = ledger.recorded(order).ok_or("no order")?;
        let typed = ledger.typed(held, self.0.store())?;
        let open = ledger.open_sentences(held, &typed, &[], states);
        let lines = open.iter().map(|one| {
            let follows = if one.follows { "…" } else { "" };
            format!("{} {}{follows}", one.number, one.text)
        });
        Ok(lines.collect())
    }

    /// Whether the owner's answer on `difference` still matters.
    fn is_needed(&self, difference: DifferenceId) -> Outcome<bool> {
        let (store, ledger) = (self.0.store(), self.ledger()?);
        let held = ledger.difference(difference).ok_or("no difference")?;
        let tasks = store.tasks()?.tasks;
        let plans = DifferencePlans::of(&tasks, |id| store.plan(id), [held])?;
        Ok(ledger.is_needed(held, &plans))
    }

    /// What `row` lacks where the differences stand as `states` tells.
    fn lacks(
        &self,
        row: &str,
        states: Option<&DifferenceStates>,
    ) -> Outcome<Vec<WordLack>> {
        let store = self.0.store();
        let words = OrderWords::read(store, store.now())?;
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

fn otherwise(what: &[&str]) -> Outcome<Says> {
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
        settled: "1".parse()?,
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
    assert!(refused.contains("P-0001/d1 stand on the rows"), "{refused}");
    let refused = shop.refused(order, &coffee, &[])?;
    assert!(refused.contains("P-0001/d1 says so already"), "{refused}");
    let refused = shop.refused(order, &otherwise(&["nothing", "d1"])?, &["Tea"])?;
    assert!(refused.contains("stands alone"), "{refused}");

    shop.says(order, &otherwise(&["d1"])?, &["Pot"])?;
    shop.says(order, &drops("d1")?, &["Tea"])?;
    assert!(shop.standing(order, "Tea")?.is_empty());
    assert_eq!(shop.standing(order, "Pot")?, ["P-0001/d1"]);
    assert!(shop.is_needed(d1)?, "Pot holds it");
    let refused = shop.refused(order, &drops("d1")?, &["Tea"])?;
    assert!(refused.contains("stands on none of the rows"), "{refused}");
    shop.says(order, &otherwise(&["nothing"])?, &["Tea"])?;

    shop.says(order, &drops("d1")?, &["Pot"])?;
    assert!(!shop.is_needed(d1)?, "each row dropped it");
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
    let settled = Says {
        settled: "3".parse()?,
        ..Says::default()
    };
    shop.says(order, &settled, &[])?;
    assert!(!shop.is_needed(dance.id)?, "it has another place");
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
    assert_eq!(shop.lacks("Tea", Some(&none))?, [place.clone()]);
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
        settled: "3".parse()?,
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
        assert_eq!(lacks, [WordLack::Difference(d1, Some(state))]);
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
