//! What a reviewer is handed around a change: what it is for, what the owner decided about that, and what others found.

use std::{
    collections::BTreeSet,
    fs,
};

use co_core::{
    PrDecided,
    PrLook,
    PrRow,
    ReposAdded,
    company::OWNER,
};
use co_fixtures::{
    github::Repo as _,
    tasks::{
        REPO,
        session,
    },
};
use co_ledger::decisions::{
    Ends,
    Level,
    Reach,
};
use co_review::{
    change::Checkout,
    diff::{
        Change,
        DiffAsk,
        Whole,
    },
    handed::{
        Handed,
        HasWords,
        Others,
    },
};
use co_store::task::{
    Task,
    Voice,
};

use super::{
    Clone,
    FOUND,
    Typed,
    pr,
};
use crate::{
    decided::Decided as _,
    findings::{
        Doc,
        FIXED,
        Found,
    },
    fixture::{
        Outcome,
        SECOND_REPO,
        Tree as _,
    },
};

const PLAN: &str = "| task | owner | files | state |\n|---|---|---|---|\n\
| **Lock: the lock holds one key.** Two keys never fit | dry-developer | company: a.txt, b1.txt, shop/door, shop/*.md | open |\n\
| Door: the door is red | dry-peer | company: door.rs | open |\n";
const INTAKE: &str = "- **Goal**: Nobody enters the shop at night.\n- **Repos**: shop\n";

impl Clone {
    /// What `key` is handed beside the change.
    fn handed(&self, key: &str) -> Outcome<Option<String>> {
        let to = HasWords::NOTHING;
        Ok(self.handed_to(key, to)?.map(|handed| handed.text))
    }

    /// The same for one that has the owner's words that `to` names.
    fn handed_to(&self, key: &str, to: HasWords<'_>) -> Outcome<Option<Handed>> {
        let change = Change::try_from(&self.pr())?;
        let clone = Checkout::at(&self.path);
        let handed = self.bench.co(key).handed(
            &DiffAsk {
                change: &change,
                clone: &clone,
                whole: &Whole::of(&change, &clone)?,
                since: false,
                on_behalf: None,
            },
            to,
        )?;
        Ok(handed)
    }

    /// The request is for the row `Lock` of a task with an aim, and the owner decided about both rows, the task, its
    /// repository and the company.
    fn for_a_row(self) -> Outcome<Clone> {
        let task = &self.bench.task;
        let folder = &self.bench.folder;
        fs::write(folder.root().join(task).join("plan.md"), PLAN)?;
        fs::write(folder.root().join(task).join("intake.md"), INTAKE)?;
        let rows = |rows: &[&str]| -> Outcome<Level> {
            Ok(Level::Task {
                task: task.parse()?,
                rows: rows
                    .iter()
                    .map(|row| row.parse())
                    .collect::<Result<_, _>>()?,
            })
        };
        let all = Ends::Replaced;
        folder.root().decide(
            task,
            &[
                (
                    "P-0001",
                    "the lock is brass",
                    Some(Reach::of(rows(&["Lock"])?, Ends::Rows)?),
                ),
                (
                    "P-0002",
                    "the door is open",
                    Some(Reach::of(rows(&["Door"])?, Ends::Rows)?),
                ),
                (
                    "P-0003",
                    "no key leaves the shop",
                    Some(Reach::of(rows(&[])?, Ends::Task)?),
                ),
                (
                    "P-0004",
                    "a tag before each release",
                    Some(Reach::of(Level::Repository(REPO.parse()?), all.clone())?),
                ),
                (
                    "P-0005",
                    "nobody works on Sunday",
                    Some(Reach::of(Level::Company, all)?),
                ),
            ],
        )?;
        let second = ReposAdded {
            repos: vec![SECOND_REPO.to_owned()],
        };
        folder.append(task, &session("local_manager"), second.into(), None)?;
        let row = PrRow {
            url: pr().into(),
            row: "Lock".to_owned(),
            beside: Vec::new(),
        };
        folder.append(task, &session("local_developer"), row.into(), None)?;
        let look = PrLook {
            url: pr().into(),
            row: "Lock".to_owned(),
            how: "shop lock --show".to_owned(),
            shows: "one key".to_owned(),
        };
        folder.append(task, &session("local_developer"), look.into(), None)?;
        Ok(self)
    }
}

/// Breaks: name a file in a folder of the row's, or one that its glob holds; take `shop/doorbell.txt` for one in
/// `shop/door`; or say it of a request without a row.
#[test]
fn the_files_that_the_row_does_not_own_are_named() -> Outcome {
    let mut clone = Clone::open(100)?.for_a_row()?;
    fs::create_dir_all(clone.path.join("shop/door"))?;
    for file in ["shop/door/hinge.txt", "shop/sign.md", "shop/doorbell.txt"] {
        clone.path.put(file, "new\n")?;
    }
    clone.path.commit_all("the shop");
    clone.heads.push(clone.path.head());
    let handed = clone.handed("peer")?.ok_or("nothing handed")?;
    let outside = "files outside those of the row:\n  b2.txt\n  b3.txt\n  b4.txt\n  b5.txt\n  shop/doorbell.txt\n";
    assert!(
        handed.contains(&format!("{outside}**What {OWNER} said.**")),
        "{handed}"
    );
    let bare = Clone::open(100)?.handed("peer")?.ok_or("nothing handed")?;
    assert!(!bare.contains("files outside"), "{bare}");
    Ok(())
}

/// Breaks: leave out the row, how to see it live, the aim, or the owner's words on the row or its whole task; take two
/// decisions whose words stand apart for one message; leave those of a wider level uncounted, or list them, and they drown
/// the rest; print a decision for another row or another repository of the task; or count the header of a file among its
/// lines.
#[test]
fn a_reviewer_is_handed_what_the_change_is_for_and_what_was_decided() -> Outcome {
    let clone = Clone::open(100)?.for_a_row()?;
    let before = clone.handed("peer")?.ok_or("nothing handed")?;
    for part in [
        "you read the whole of it as developer; files: 6, lines added: 300, removed: 100\n",
        "Nobody enters the shop at night.",
        "row Lock: the lock holds one key. Two keys never fit Files: company: a.txt, b1.txt, shop/door, shop/*.md.",
        "how to see Lock live, in its builder's words: `shop lock --show`, which has to show: one key\n",
        "  > ⟪words of P-0001⟫\n  Summary P-0001: the lock is brass\n",
        "  > words of P-0003\n  Summary P-0003: no key leaves the shop\n",
        &format!("1 for {REPO} (`co decision list --for {REPO}`)"),
        "1 for the company (`co decision list --for company`)",
    ] {
        assert!(before.contains(part), "{part}: {before}");
    }
    for other in [
        "the door is",
        "a tag before each release",
        "nobody works on Sunday",
        "the infra is rented",
    ] {
        assert!(!before.contains(other), "{other}: {before}");
    }
    Ok(())
}

/// Breaks: print again what the reader has; leave out the part to judge by with it, or that an order for the whole task holds;
/// or print past the room without naming what is left.
#[test]
fn a_reader_who_has_the_owners_words_gets_what_to_judge_by_alone() -> Outcome {
    let clone = Clone::open(100)?.for_a_row()?;
    let to = |marks, room| clone.handed_to("peer", HasWords { marks, room });
    let nothing = BTreeSet::new();
    let first = to(&nothing, usize::MAX)?.ok_or("nothing handed")?;
    assert_eq!(first.words.len(), 2, "{first:?}");
    let again = to(&first.words, usize::MAX)?.ok_or("nothing handed")?.text;
    assert!(
        again.contains("  > ⟪words of P-0001⟫\n  Summary P-0001: the lock is brass\n"),
        "{again}"
    );
    assert!(
        again.contains("in this conversation already: P-0003\n"),
        "{again}"
    );
    assert!(!again.contains("words of P-0003"), "{again}");
    let short = to(&nothing, 10)?.ok_or("nothing handed")?;
    assert!(short.words.is_empty(), "{short:?}");
    assert!(
        short.text.contains("`co decision show P-0003`"),
        "{short:?}"
    );
    Ok(())
}

/// Breaks: name a commit of the change itself, which tells what its author says of it; or a file that the base lacks.
#[test]
fn the_last_commits_of_a_file_are_those_before_the_change() -> Outcome {
    let clone = Clone::open(100)?;
    let change = Change::try_from(&clone.pr())?;
    let checkout = Checkout::at(&clone.path);

    let told = Whole::of(&change, &checkout)?.history(&checkout);

    let (first, lines) = told.split_once('\n').ok_or("no line")?;
    assert_eq!(first, "the last commits of its files before it:");
    let lines: Vec<&str> = lines.lines().collect();
    let [line] = lines[..] else {
        return Err(told.into());
    };
    assert!(
        line.starts_with("- a.txt: ") && line.ends_with(" base"),
        "{told}"
    );
    Ok(())
}

/// Breaks: keep silent of the files behind the first ones, which a reader then takes for files without a commit; or count one
/// that the change adds.
#[test]
fn files_whose_last_commits_are_not_told_are_counted() -> Outcome {
    let clone = Clone::open(100)?;
    let put = |text: &str| -> Outcome {
        (0..45).try_for_each(|nth| clone.path.put(&format!("f{nth:02}.txt"), text))?;
        Ok(())
    };
    put("one\n")?;
    let base = clone.path.commit_all("many files");
    put("two\n")?;
    clone.path.put("new.txt", "new\n")?;
    let head = clone.path.commit_all("all of them");
    let mut change = Change::try_from(&clone.pr())?;
    change.base = base.parse()?;
    change.head = head.parse()?;
    let checkout = Checkout::at(&clone.path);

    let told = Whole::of(&change, &checkout)?.history(&checkout);

    assert!(told.contains("- f39.txt: "), "{told}");
    assert!(!told.contains("- f40.txt: "), "{told}");
    let end = "files that stood there before it and are not told of here: 5\n";
    assert!(told.ends_with(end), "{told}");
    Ok(())
}

/// Breaks: hand it to the author too, whose own change it is; or refuse a reader without a role in the task.
#[test]
fn its_author_and_who_has_no_role_are_handed_nothing() -> Outcome {
    let clone = Clone::open(100)?.for_a_row()?;
    assert_eq!(clone.handed("developer")?, None);
    assert_eq!(clone.handed("nobody")?, None);
    Ok(())
}

/// Breaks: show a reviewer its own findings, or the author those it has to mend; keep a round that a later one of the same
/// reviewer replaced; or go on asking for one who approved since.
#[test]
fn whoever_gave_a_verdict_reads_what_others_still_ask_to_change() -> Outcome {
    let clone = Clone::open(100)?;
    let changes = |text, prior| Typed {
        doc: Doc::of("changes", &[Found { text, ..FOUND }]).after(prior),
        ..Typed::whole()
    };
    clone.typed("peer", &clone.heads[3], changes("an older round", &[]))?;
    let task =
        clone.typed("peer", &clone.heads[4], changes("drops the row", &[FIXED]))?;
    let read_by = |task: &Task, key: &str, role: &str| {
        let member = format!("local_{key}");
        let voice = match key {
            "developer" => Voice::work(&member),
            _ => Voice::review(&member),
        };
        Others::on(task, &pr(), voice, &role.into()).to_string()
    };
    assert_eq!(read_by(&task, "peer", "developer"), "");
    assert_eq!(read_by(&task, "developer", "developer"), "");
    let read = read_by(&task, "team-lead", "team-lead");
    let asks = format!(
        "developer at {}:\n1. medium, now, a.txt:3: drops the row\n",
        &clone.heads[4][..7]
    );
    assert!(
        read.ends_with(&asks) && read.contains("Does your verdict stand?"),
        "{read}"
    );
    let fixed = Typed {
        doc: Doc::of("approve", &[]).after(&[FIXED]),
        ..Typed::whole()
    };
    let task = clone.typed("peer", &clone.heads[5], fixed)?;
    assert_eq!(read_by(&task, "team-lead", "team-lead"), "");
    Ok(())
}

/// Breaks, each in turn: leave out what a merge by the owner's decision asks of an architect; ask it of a developer; or
/// ask it of a decision that holds no more.
#[test]
fn an_architect_is_handed_the_decision_that_a_request_is_to_merge_by() -> Outcome {
    let clone = Clone::open(100)?.for_a_row()?;
    let by = |id: &str| -> Outcome {
        let decided = PrDecided {
            url: pr().into(),
            decision: id.parse()?,
        };
        let developer = session("local_developer");
        let Clone { bench, .. } = &clone;
        bench
            .folder
            .append(&bench.task, &developer, decided.into(), None)?;
        Ok(())
    };
    let asks = "approve with `--checks covers:";
    let handed = |key| -> Outcome<String> { Ok(clone.handed(key)?.unwrap_or_default()) };
    assert!(!handed("architect")?.contains(asks));
    by("P-0005")?;
    let told = handed("architect")?;
    assert!(told.contains(&format!("{asks}P-0005`")), "{told}");
    assert!(!handed("peer")?.contains(asks));
    by("P-0099")?;
    assert!(!handed("architect")?.contains(asks));
    Ok(())
}
