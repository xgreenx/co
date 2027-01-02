//! A row held against the owner's words by a separate reader: which rows are read, which findings count, and what answers one.

use co_core::{
    Build,
    DecisionId,
    FindingId,
};
use co_fixtures::tasks::session;
use co_ledger::{
    Signature,
    decisions::{
        Claim,
        Compared,
        DifferenceState,
        DifferenceStates,
        HeldRow,
        People,
        Reader,
        RowText,
        Says,
        Second,
    },
};
use co_store::WordLack;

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

/// The order of the tests here, and the sentence of it that the row Tea builds.
const SAID: &str = "Pour the tea hot.";
const PARTS: &[&str] = &["T-0001/Tea=Pour the tea hot."];

/// What a reader claims, a sentence and what comes instead.
type Claims<'c> = &'c [(&'c str, &'c str)];

impl Shop {
    /// The plan is one row, Tea, which names `file`, has `points` and does `what`.
    fn plans_tea(&self, file: &str, points: u8, what: &str) -> Outcome {
        self.plans(&format!(
            "| task | owner | files | feature | what | gives | points | state |\n|---|---|---|---|---|---|---|---|\n\
             | Tea | free (developer) | `{file}` | Tea | {what} | tea | {points} | open |\n"
        ))
    }

    /// A large row Tea, with its order and the word that it does nothing otherwise.
    fn large(&self) -> Outcome<DecisionId> {
        self.plans_tea("a.rs", 8, "pours it")?;
        let order = self.order(TASK, &message(1, SAID)?, PARTS, |d| d)?;
        self.says(order, &otherwise(&["nothing"])?, &["Tea"])?;
        Ok(order)
    }

    /// The reader says `claims` of `row` against `order`, or why it gave no answer.
    fn reads(
        &self,
        order: DecisionId,
        row: RowText,
        claims: Result<Claims<'_>, &str>,
    ) -> Outcome<Compared> {
        let (store, ledger) = (self.0.store(), self.ledger()?);
        let held = ledger.recorded(order).ok_or("no order")?;
        let claims = claims.map(|claims| {
            let claims = claims.iter().map(|(sentence, otherwise)| Claim {
                sentence: (*sentence).to_owned(),
                otherwise: (*otherwise).to_owned(),
            });
            claims.collect::<Vec<_>>()
        });
        let read = ledger.compared(
            HeldRow {
                order: held,
                typed: &ledger.typed(held, store)?,
                row,
                claims: claims.as_deref().map_err(|why| (*why).to_owned()),
                at: "2026-12-17T11:30:00+00:00".parse()?,
            },
            &approvals(),
        );
        store.write(|write| write.add_rows(&[read.line()], "read"))?;
        Ok(read)
    }

    /// The reader finds of a large row that it pours the tea cold: the finding.
    fn found(&self) -> Outcome<FindingId> {
        let order = self.large()?;
        let read = self.reads(order, self.row("Tea")?, Ok(&[(SAID, "it is cold")]))?;
        Ok(read.findings[0].id)
    }

    /// The word of `by` that `finding` is none, or their doubt.
    fn says_of(&self, finding: FindingId, by: &str, doubt: Option<&str>) -> Outcome {
        let second = Second {
            finding,
            doubt,
            signature: Signature {
                by,
                at: "2026-12-17T12:00:00+00:00".parse()?,
            },
        };
        let none = DifferenceStates::default();
        let ledger = self.ledger()?;
        let lines = ledger.second(second, Some(&none), &approvals())?;
        self.0
            .store()
            .write(|write| write.add_rows(&lines, "a second person"))?;
        Ok(())
    }

    /// What Tea lacks where the owner answered nothing.
    fn tea_lacks(&self) -> Outcome<Vec<WordLack>> {
        self.lacks("Tea", Some(&DifferenceStates::default()))
    }
}

/// The word that the finding `f1` is none.
fn same(why: &str) -> Outcome<Says> {
    Ok(Says {
        same: vec![format!("f1: {why}").parse()?],
        ..Says::default()
    })
}

/// Breaks: read every row; pass over a small one that names a file of keys, or a folder that holds one; or not look again once a row has
/// more points.
#[test]
fn a_large_row_and_one_of_a_risky_file_wait_for_the_reader() -> Outcome {
    let shop = Shop::open()?;
    let order = shop.large()?;
    for (file, points, waits) in [
        ("a.rs", 5, false),
        ("a.rs", 13, true),
        ("build/approvals.toml", 3, true),
        ("build/", 3, true),
        ("build/*.toml", 3, true),
        ("web/", 3, false),
    ] {
        shop.plans_tea(file, points, "pours it")?;
        let unread = shop.tea_lacks()?.contains(&WordLack::Unread(order));
        assert_eq!(unread, waits, "{file}, {points}");
    }
    Ok(())
}

/// Breaks: keep a finding on words that the owner did not type; cut the sentence to what was quoted; or write down a credential.
#[test]
fn a_finding_quotes_a_sentence_of_the_owner_s() -> Outcome {
    let shop = Shop::open()?;
    let order = shop.large()?;
    let token = format!("it sends ghp_{}", "a".repeat(36));
    let claims = [
        ("Pour it cold.", "it is hot"),
        ("the tea hot", "it is cold"),
        (SAID, token.as_str()),
    ];
    let read = shop.reads(order, shop.row("Tea")?, Ok(&claims))?;
    let sentences: Vec<&str> = read
        .findings
        .iter()
        .map(|one| one.sentence.as_str())
        .collect();
    assert_eq!(sentences, [SAID, SAID]);
    assert_eq!(read.findings[0].otherwise, "it is cold");
    assert!(
        !read.findings[1].otherwise.contains("ghp_"),
        "{:?}",
        read.findings[1]
    );
    let ids: Vec<String> = read.findings.iter().map(|one| one.id.to_string()).collect();
    assert_eq!(ids, ["P-0001/f1", "P-0001/f2"]);
    Ok(())
}

/// Breaks: let an answer count for a text that the reader did not see.
#[test]
fn a_changed_row_is_read_again() -> Outcome {
    let shop = Shop::open()?;
    let order = shop.large()?;
    let before = shop.row("Tea")?;
    shop.plans_tea("a.rs", 8, "pours it cold")?;
    shop.says(order, &otherwise(&["nothing"])?, &["Tea"])?;
    shop.reads(order, before, Ok(&[]))?;
    assert_eq!(shop.tea_lacks()?, [WordLack::Unread(order)]);
    shop.reads(order, shop.row("Tea")?, Ok(&[]))?;
    assert_eq!(shop.tea_lacks()?, []);
    Ok(())
}

/// Breaks: let a reader that gives no answer keep a row from its work.
#[test]
fn a_row_goes_on_where_the_reader_gave_no_answer() -> Outcome {
    let shop = Shop::open()?;
    let order = shop.large()?;
    shop.reads(order, shop.row("Tea")?, Err("no answer in 60 s"))?;
    assert_eq!(shop.tea_lacks()?, []);
    Ok(())
}

/// Breaks: let the writer's word alone free the row, or the writer confirm their own; or rest it once a second person did.
#[test]
fn a_finding_called_none_rests_the_row_until_a_second_person_confirms() -> Outcome {
    let shop = Shop::open()?;
    let id = shop.found()?;
    assert_eq!(shop.tea_lacks()?, [WordLack::Finding(id)]);
    let early = shop
        .says_of(id, "bob", None)
        .expect_err("nobody called it so");
    assert!(
        early.to_string().contains("waits for no second person"),
        "{early}"
    );
    shop.says(id.order, &same("hot is how tea is poured")?, &["Tea"])?;
    assert_eq!(shop.tea_lacks()?, [WordLack::Unseconded(id)]);
    let own = shop.says_of(id, "ada", None).expect_err("their own word");
    assert!(own.to_string().contains("your own word"), "{own}");
    shop.says_of(id, "bob", None)?;
    assert_eq!(shop.tea_lacks()?, []);
    Ok(())
}

/// Breaks: let the row go on after a doubt; or ask the owner of nothing.
#[test]
fn a_doubt_puts_the_finding_to_the_owner() -> Outcome {
    let shop = Shop::open()?;
    let id = shop.found()?;
    shop.says(id.order, &same("hot is how tea is poured")?, &["Tea"])?;
    shop.says_of(id, "bob", Some("the row says nothing of it"))?;
    let lacks = shop.tea_lacks()?;
    assert!(
        matches!(lacks.as_slice(), [WordLack::Difference(_, _)]),
        "{lacks:?}"
    );
    let ledger = shop.ledger()?;
    let asked: Vec<_> = ledger.differences(id.order).collect();
    let [one] = asked.as_slice() else {
        return Err(format!("one difference: {asked:?}").into());
    };
    assert_eq!(one.finding, Some(id));
    assert_eq!(one.instead.proposed, "it is cold");
    assert_eq!(one.instead.why, "the row says nothing of it");
    Ok(())
}

/// Breaks: rest the row for the finding beside the difference that the writer gave in its place; or after the owner's no to it.
#[test]
fn a_difference_takes_the_place_of_its_finding() -> Outcome {
    let shop = Shop::open()?;
    let id = shop.found()?;
    let says = otherwise(&["f1: it is poured cold; why: the stove is out"])?;
    let word = shop.says(id.order, &says, &["Tea"])?;
    let difference = word.otherwise[0].id;
    let lacks = |told: DifferenceState| {
        let states = [(difference, told)].into_iter().collect();
        shop.lacks("Tea", Some(&states))
    };
    for lack in lacks(DifferenceState::Refused)? {
        assert!(!matches!(lack, WordLack::Finding(_)), "{lack:?}");
    }
    assert_eq!(lacks(DifferenceState::Agreed)?, []);
    Ok(())
}

/// Breaks: show a sentence of a closed task in a finding to who is no member of it; or call one of them as the second person.
#[test]
fn a_finding_on_a_closed_task_stays_with_its_members() -> Outcome {
    const SEALED: &str = "T-0008";
    let shop = Shop::open()?;
    let order = shop.order(SEALED, &message(1, SAID)?, &[], |d| d)?;
    let mut row = shop.row("Tea")?;
    row.row.task = SEALED.parse()?;
    let read = shop.reads(order, row, Ok(&[(SAID, "it is cold")]))?;
    let (store, ledger) = (shop.0.store(), shop.ledger()?);
    let finding = &read.findings[0];
    for (key, shown) in [("keeper", true), ("developer", false)] {
        let session = session(&format!("local_{key}"));
        let closed = Build::compiled().closed_tasks()?;
        let reader = Reader::member(store.reading(), &session, closed);
        let told = ledger.finding_for(finding, store, &reader);
        assert_eq!(told.contains(SAID), shown, "{key}: {told}");
        assert_eq!(told.contains("it is cold"), shown, "{key}: {told}");
    }
    let people = People::load(store.reading(), &Build::compiled())?;
    let by = ("dry-developer", &read.row.row);
    let seconds = ledger.seconds_of(finding, by, store, &people)?;
    assert_eq!(seconds, ["local_keeper"]);
    Ok(())
}
