//! What the end of a row asks whoever did it, whom it asks, and what the log keeps of the answer.

use std::{
    fs,
    path::Path,
};

use co_core::{
    Body,
    Learned,
    PrLinked,
    PrRow,
    PrSettled,
    PrState,
    RowAsked,
    Summed,
};
use co_fixtures::{
    github::FakeGitHub,
    pr,
    tasks::pull,
};
use co_review::finish::{
    Done,
    Finish,
    How,
    Proof,
};
use co_store::{
    order::Subtask,
    task::Tasks as _,
};

use crate::fixture::{
    Desk,
    Outcome,
    Refused,
};

const ONE: &str = pr!(21);
/// Another request of the same row.
const NEXT: &str = pr!(22);
const TODAY: &str = "Did you learn what the next one needs?";
const SENTENCE: &str = "What cost you time or surprised you in";
const DRAFTS: &str = "Your summary says that this was tried and failed:\n1. Gas: no pipe.\n2. Coal: it smokes.\nWould";

/// A task whose row A `dev-9` took, and `table` in the settings of the memory, kept in `at`.
fn desk(at: &Path, table: &str) -> Outcome<Desk> {
    let text = format!("only_way = true\n{table}");
    let desk = Desk::open()?.with_settings(at, "memory.toml", &text)?;
    desk.hire("dev-9", "developer", "claude")?;
    let plan = "| row | owner | after | state |\n|---|---|---|---|\n| A. the gate | dev-9 | | open |\n";
    fs::write(desk.path("plan.md"), plan)?;
    desk.co("dev-9").take(desk.id(), "A")?;
    Ok(desk)
}

impl Desk {
    /// `dev-9` links `url` for row A, and it merges.
    fn merges_a(&self, url: &str) -> Outcome {
        let linked = PrLinked {
            url: pull(url).into(),
            author: String::new(),
        };
        self.write_as("dev-9", linked)?;
        let named = PrRow {
            url: pull(url).into(),
            row: "A".into(),
            beside: Vec::new(),
        };
        self.write_as("dev-9", named)?;
        let merged = PrSettled {
            url: pull(url).into(),
            state: PrState::Merged,
        };
        self.write_as("manager", merged)
    }

    /// What `dev-9` hears as the merges of `urls` end row A.
    fn heard_at_the_merge(&self, urls: &[&str]) -> Outcome<String> {
        let merged = urls.iter().map(|url| pull(url).into()).collect();
        let words = self.co("manager").end_merged(self.id(), "A", &merged)?;
        let [word] = &words[..] else {
            return Err(format!("{words:?}").into());
        };
        assert_eq!(word.member, "local_dev-9");
        Ok(word.text.clone())
    }

    /// Whom the ends of rows asked, as the log keeps it.
    fn asked_at_ends(&self) -> Outcome<Vec<RowAsked>> {
        let task = self.store().load(&self.task)?;
        let ends = task.events.iter().filter_map(|event| match &event.body {
            Body::Finished(end) => Some(end.asked.clone()),
            _ => None,
        });
        Ok(ends.flatten().collect())
    }

    /// Every answer of `dev-9` on row A, in order.
    fn answers(&self) -> Outcome<Vec<(Option<String>, bool)>> {
        let task = self.store().load(&self.task)?;
        let said = task.events.iter().filter_map(|event| match &event.body {
            Body::Learned(said) if said.row.as_deref() == Some("A") => {
                Some((said.says.clone(), said.note.is_some()))
            }
            _ => None,
        });
        Ok(said.collect())
    }

    fn sums_up(&self, text: &str) -> Outcome {
        let summed = Summed {
            row: "A".into(),
            text: text.into(),
        };
        self.write_as("dev-9", summed)
    }

    fn row_a(&self) -> Subtask {
        Subtask {
            task: self.id().clone(),
            row: "A".into(),
        }
    }
}

fn asked(drafts: &[&str]) -> RowAsked {
    RowAsked {
        member: "local_dev-9".into(),
        drafts: drafts.iter().map(|one| (*one).to_owned()).collect(),
    }
}

/// Breaks: ask whom the settings do not name; ask for a sentence beside the line on a note; or ask in the words and not in the log.
#[test]
fn the_end_of_a_row_asks_whom_the_settings_name() -> Outcome {
    for (table, says, kept) in [
        ("", TODAY, vec![]),
        ("[row_end]\nasks = [\"dev-3\"]\n", TODAY, vec![]),
        (
            "[row_end]\nasks = [\"dev-9\"]\n",
            SENTENCE,
            vec![asked(&[])],
        ),
    ] {
        let at = tempfile::tempdir()?;
        let desk = desk(at.path(), table)?;
        desk.merges_a(ONE)?;
        let text = desk.heard_at_the_merge(&[ONE])?;
        let both = [TODAY, SENTENCE].map(|words| text.contains(words));
        assert_eq!(both, [TODAY, SENTENCE].map(|words| words == says), "{text}");
        assert!(text.contains("Clean up:"), "{text}");
        assert_eq!(desk.asked_at_ends()?, kept, "{table}");
    }
    Ok(())
}

/// Breaks: make drafts of another part of the summary; ask for a sentence where it has none; or take the summary of somebody else.
#[test]
fn what_was_tried_and_failed_comes_back_as_drafts() -> Outcome {
    let tried = "**Tried and failed**\n- Gas: no pipe.\n- Coal: it smokes.\n\n**Limits:** none.\n";
    let none = "**Done:** the gate.\n**Tried and failed:** nothing.\n";
    for (summary, kept) in [
        (tried, vec![asked(&["Gas: no pipe.", "Coal: it smokes."])]),
        (none, vec![]),
    ] {
        let at = tempfile::tempdir()?;
        let desk = desk(at.path(), "[row_end]\ndrafts = [\"dev-9\"]\n")?;
        desk.sums_up(summary)?;
        desk.merges_a(ONE)?;
        let text = desk.heard_at_the_merge(&[ONE])?;
        assert_eq!(text.contains(DRAFTS), !kept.is_empty(), "{text}");
        assert!(!text.contains(TODAY) && !text.contains(SENTENCE), "{text}");
        assert_eq!(desk.asked_at_ends()?, kept);
    }
    Ok(())
}

/// Breaks: pass over a summary that another chat wrote, which was lent the conversation; or make drafts of one that tells of the work
/// before the take.
#[test]
fn drafts_come_from_what_was_written_since_the_take() -> Outcome {
    let summed = || Summed {
        row: "A".into(),
        text: "**Tried and failed:** gas, no pipe.\n".into(),
    };
    for (since, kept) in [(true, vec![asked(&["gas, no pipe."])]), (false, vec![])] {
        let at = tempfile::tempdir()?;
        let mut desk = desk(at.path(), "[row_end]\ndrafts = [\"dev-9\"]\n")?;
        desk.hire("dev-3", "developer", "claude")?;
        if since {
            desk = desk.later();
        }
        desk.write_as("dev-3", summed())?;
        if !since {
            desk = desk.later();
            let plan = "| row | owner | after | state |\n|---|---|---|---|\n| A. the gate | dev-9 | | open |\n";
            fs::write(desk.path("plan.md"), plan)?;
            desk.co("dev-9").take(desk.id(), "A")?;
        }
        desk.merges_a(ONE)?;
        desk.heard_at_the_merge(&[ONE])?;
        assert_eq!(desk.asked_at_ends()?, kept, "{since}");
    }
    Ok(())
}

/// Break: ask again as a row that did not work ends once more.
#[test]
fn a_row_that_ends_again_asks_nobody_twice() -> Outcome {
    let at = tempfile::tempdir()?;
    let desk = desk(at.path(), "[row_end]\nasks = \"all\"\n")?;
    desk.merges_a(ONE)?;
    assert!(desk.heard_at_the_merge(&[ONE])?.contains(SENTENCE));
    let plan = desk.file("plan.md").replace("| done |", "| open |");
    fs::write(desk.path("plan.md"), plan)?;
    desk.merges_a(NEXT)?;
    let text = desk.heard_at_the_merge(&[ONE, NEXT])?;
    assert!(!text.contains(SENTENCE) && !text.contains(TODAY), "{text}");
    assert_eq!(desk.asked_at_ends()?, [asked(&[])]);
    Ok(())
}

/// Breaks: ask of a row that was given up; or log that its builder was asked where a lead alone read the end.
#[test]
fn nobody_is_asked_of_a_row_given_up_or_ended_by_another() -> Outcome {
    let proof = [Proof::Link("https://example.org/gate".into())];
    let (seen, parts) = ("the gate: it opens".parse()?, ["1=done".parse()?]);
    let done = Done {
        results: &proof,
        seen: Some(&seen),
        parts: &parts,
        ..Done::default()
    };
    for (key, how, kept) in [
        ("manager", How::Dropped("nobody wants it"), vec![]),
        ("manager", How::Done(done), vec![]),
        ("dev-9", How::Done(done), vec![asked(&[])]),
    ] {
        let at = tempfile::tempdir()?;
        let desk = desk(at.path(), "[row_end]\nasks = \"all\"\n")?;
        let end = desk
            .co(key)
            .finish(desk.id(), "A", how, None::<&FakeGitHub>)?;
        assert!(matches!(end, Finish::Closed(_)));
        assert_eq!(desk.asked_at_ends()?, kept, "{key}");
    }
    Ok(())
}

/// Breaks: record an answer again; take `nothing` after another answer; or ask at the close of the task who answered for its row.
#[test]
fn an_answer_for_a_row_is_kept_once_and_counts_at_the_close() -> Outcome {
    let at = tempfile::tempdir()?;
    let desk = desk(at.path(), "[row_end]\nasks = \"all\"\n")?;
    let says = Learned {
        says: Some("The gate opens inwards.".into()),
        ..Learned::default()
    };
    for learned in [says.clone(), says, Learned::default()] {
        desk.co("dev-9").learned_in(&desk.row_a(), learned)?;
    }
    let kept = [(Some("The gate opens inwards.".to_owned()), false)];
    assert_eq!(desk.answers()?, kept);
    let task = desk.store().load(&desk.task)?;
    assert!(task.learned.contains_key("local_dev-9"));
    assert!(task.learned_owed.is_none() && task.open());
    let other = Subtask {
        row: "Z".into(),
        ..desk.row_a()
    };
    let refused = desk.co("dev-9").learned_in(&other, Learned::default());
    assert!(refused.refused().contains('Z'));
    Ok(())
}

/// Breaks: count the drafts from nought; or give one member those of another.
#[test]
fn a_draft_is_named_by_its_number() -> Outcome {
    let at = tempfile::tempdir()?;
    let desk = desk(at.path(), "[row_end]\ndrafts = \"all\"\n")?;
    desk.sums_up("**Tried and failed:** gas, no pipe.\n")?;
    desk.merges_a(ONE)?;
    desk.heard_at_the_merge(&[ONE])?;
    let draft = |key: &str, n| desk.co(key).draft_of(&desk.row_a(), n);
    assert_eq!(draft("dev-9", 1)?, "gas, no pipe.");
    for (key, n) in [("dev-9", 0), ("dev-9", 2), ("developer", 1)] {
        assert!(draft(key, n).refused().contains("none is"), "{key} {n}");
    }
    Ok(())
}
