//! The plan rows of the notes a program could take the place of.

use std::slice;

use co_core::{
    NoteId,
    company::PROGRAM_REPOSITORY,
};
use co_fixtures::{
    github::FakeGitHub,
    tasks::AT,
};
use co_ledger::{
    Signature,
    notes::{
        End,
        Ending,
        Form,
        Line,
        Move,
        Moving,
        Needed,
        Notes,
        Place,
        Program,
        Source,
        State,
        Topic,
        Without,
    },
};
use co_review::{
    finish::{
        Done,
        How,
        Proof,
    },
    program::{
        HEADING,
        SmallTask,
        built,
    },
};
use co_store::Plan;

use crate::fixture::{
    Desk,
    Outcome,
};

/// A plan with rows of its own and a section after them.
const HELD: &str = "# plan\n\n| task | owner | files it owns | state |\n|---|---|---|---|\n\
| **A. one** | dev-1 | `a` | open |\n\n## Layers\n\nText.\n";

/// What the note `note` asks of `git push`.
fn push(note: &str) -> Outcome<SmallTask<'_>> {
    Ok(SmallTask {
        note: note.parse::<NoteId>()?,
        command: "git push",
        does: "refuse a branch\nbehind its remote.",
        without: "! [rejected] a | b (fetch first)".into(),
    })
}

/// Breaks: write the row where the plan's first table ends, and it stands among the lead's rows; leave a pipe bare, and
/// the row has a cell too many; name an owner, and `co take` refuses it.
#[test]
fn a_note_gets_a_free_row_in_a_table_of_its_own_at_the_plans_end() -> Outcome {
    let after = push("N-0007")?.into_plan(HELD);
    let row = format!(
        "| **N-0007.** `git push`: refuse a branch behind its remote. Without it: \"! [rejected] a \\| b (fetch \
         first)\" (N-0007). First look whether it is worth a program: count it over 7 days of sessions. One \
         that refuses something goes live only with the owner's word on that count. The notes serve until the row is `done`, and stay if it is `dropped`. Notes: N-0007. | free (developer) | \
         {PROGRAM_REPOSITORY} | none | open |\n"
    );
    let head =
        "| task | owner | files it owns | feature | state |\n|---|---|---|---|---|\n";
    assert_eq!(after, format!("{HELD}\n{HEADING}\n\n{head}{row}"));
    let plan = Plan::from(after.as_str());
    assert_eq!(plan.misshapen(), Vec::<String>::new());
    let [taken] = plan.named(&["N-0007"]).try_into().expect("one row");
    assert_eq!(taken.free_for(), Some("developer"));

    let other = SmallTask {
        command: "co plan",
        ..push("N-0008")?
    };
    let two = other.into_plan(&format!("{after}\nWords after the table.\n"));
    let (first, second) = two
        .split_once(row.as_str())
        .expect("the first row stays as it was");
    assert_eq!(first, format!("{HELD}\n{HEADING}\n\n{head}"));
    assert!(second.starts_with("| **N-0008.** `co plan`: "), "{second}");
    assert!(
        second.ends_with("| open |\n\nWords after the table.\n"),
        "{second}"
    );
    Ok(())
}

/// Breaks: compare the note alone, and one command fills the plan; join a closed row, and nobody reads the note; look
/// for the note in open rows alone, and a dropped one is asked again; read no note once a lead wrote after them, and
/// the same.
#[test]
fn a_second_note_on_the_command_joins_the_open_row_and_none_is_asked_twice() -> Outcome {
    let one = push("N-0007")?.into_plan(HELD);
    let taken = one.replace(
        "Notes: N-0007.",
        "Notes: N-0007. https://github.com/o/r/pull/1",
    );
    let taken = taken.replace("free (developer)", "dev-4 (took; was free (developer))");
    let spaced = SmallTask {
        command: "`git  push`",
        does: "name the branch's remote.",
        ..push("N-0009")?
    };
    let two = spaced.into_plan(&taken);
    assert_eq!(Plan::from(two.as_str()).rows().len(), 2, "{two}");
    let joined = "stay if it is `dropped`. Also: name the branch's remote. Without it: \"! [rejected] a \\| b \
                  (fetch first)\" (N-0009). Notes: N-0007, N-0009. https://github.com/o/r/pull/1 | dev-4 (took;";
    assert!(two.contains(joined), "{two}");
    let same = push("N-0010")?.into_plan(&taken);
    assert_eq!(
        same,
        taken.replace("Notes: N-0007.", "Notes: N-0007, N-0010.")
    );
    let dropped = two.replace(
        &format!("{PROGRAM_REPOSITORY} | none | open"),
        &format!("{PROGRAM_REPOSITORY} | dropped"),
    );
    for held in [&two, &dropped] {
        for note in ["N-0007", "N-0009"] {
            assert_eq!(&push(note)?.into_plan(held), held, "{note}");
        }
    }
    let third = push("N-0010")?.into_plan(&dropped);
    assert_eq!(Plan::from(third.as_str()).open_rows().len(), 2, "{third}");
    Ok(())
}

/// A lead may write before the command, or write the row anew: it is still the note's own.
#[test]
fn a_row_a_lead_wrote_into_is_still_its_note_s() -> Outcome {
    let open = push("N-0007")?.into_plan(HELD);
    let counted = open.replace(
        "**N-0007.** `git push`:",
        "**N-0007.** `[no build]` **Count first** (14 days). `git push`:",
    );
    let (before, _) = open.split_once("`git push`").ok_or("a row")?;
    let anew = format!(
        "{before}Count the refused pushes. | dev-4 | {PROGRAM_REPOSITORY} | none | open |\n"
    );
    for held in [&counted, &anew] {
        for state in ["open", "dropped"] {
            let held = held.replace(
                &format!("{PROGRAM_REPOSITORY} | none | open"),
                &format!("{PROGRAM_REPOSITORY} | none | {state}"),
            );
            assert_eq!(push("N-0007")?.into_plan(&held), held);
        }
        let done = held.replace(
            &format!("{PROGRAM_REPOSITORY} | none | open"),
            &format!("{PROGRAM_REPOSITORY} | none | done"),
        );
        assert_eq!(built(held, &done), ["N-0007".parse()?].into());
    }
    let joined = push("N-0010")?.into_plan(&counted);
    assert_eq!(
        joined,
        counted.replace("Notes: N-0007.", "Notes: N-0007, N-0010.")
    );
    assert_eq!(
        Plan::from(push("N-0010")?.into_plan(&anew).as_str())
            .open_rows()
            .len(),
        3
    );
    Ok(())
}

/// Breaks: end a dropped row's notes; read a row that was done before; read another table's row.
#[test]
fn a_row_closed_as_done_names_its_notes_and_a_dropped_one_none() -> Outcome {
    let open = push("N-0009")?.into_plan(&push("N-0007")?.into_plan(HELD));
    let with = |state: &str| {
        open.replace(
            &format!("{PROGRAM_REPOSITORY} | none | open"),
            &format!("{PROGRAM_REPOSITORY} | none | {state}"),
        )
    };
    let notes = |ids: &[&str]| ids.iter().map(|id| id.parse()).collect::<Result<_, _>>();
    assert_eq!(built(&open, &with("done")), notes(&["N-0007", "N-0009"])?);
    for (before, after) in [
        (open.clone(), with("dropped")),
        (open.clone(), open.replace("`a` | open", "`a` | done")),
        (with("done"), with("done")),
    ] {
        assert_eq!(built(&before, &after), notes(&[])?);
    }
    Ok(())
}

impl Desk {
    /// Writes a note on `command` into the notes log, and moves it to live when `live` is set.
    pub(crate) fn note(&self, command: Option<&str>, live: bool) -> Outcome<NoteId> {
        let quote = Place {
            session: "local_dev".into(),
            entry: "5f1c-a7".into(),
            quote: "! [rejected] (fetch first)".into(),
        };
        let form = Form {
            text: "Fetch before a push.".parse()?,
            needed: Needed::Topic(Topic {
                topic: "git".into(),
                question: "Why was my push rejected?".into(),
            }),
            program: command.map(|command| Program {
                command: command.into(),
                does: "Fetch first.".into(),
            }),
            without: Without::Harm(quote.clone()),
            source: Source::Session(quote),
            touches: Vec::new(),
            roles: Vec::new(),
            repositories: Vec::new(),
            learned_in: None,
        };
        let now = "2026-12-22T14:00:00+00:00".parse()?;
        let co = self.co("manager");
        let approvals = &co.config.approvals;
        let (added, line) =
            self.notes()?
                .add(form.checked(approvals)?, "dry-developer", None, now)?;
        self.line(line)?;
        if live {
            let (_, line) = self.notes()?.move_to(
                added.note.id,
                Moving {
                    to: Move::Live {
                        topic: None,
                        found: None,
                        text: None,
                    },
                    because: "true today",
                },
                Signature {
                    by: "reader",
                    at: now,
                },
                approvals,
            )?;
            self.line(line)?;
        }
        Ok(added.note.id)
    }

    fn line(&self, line: Line) -> Outcome {
        Ok(self
            .store()
            .write(|write| write.add_rows(slice::from_ref(&line), "notes"))?)
    }

    fn notes(&self) -> Outcome<Notes> {
        Ok(Notes::of(self.store())?)
    }
}

/// Breaks: ask of a waiting note, and a row stands for what the reader may refuse; leave the state out of the plan's
/// write, and a built note is shown on; end a note once more, and the row cannot be closed.
#[test]
fn a_live_note_gets_its_row_and_the_row_closed_as_done_ends_it() -> Outcome {
    let desk = Desk::open()?;
    desk.note(Some("git push"), false)?;
    desk.note(None, true)?;
    let (pushed, planned) = (
        desk.note(Some("git push"), true)?,
        desk.note(Some("co plan"), true)?,
    );
    let co = desk.co("developer");
    let written = co.note_tasks(&desk.task)?;
    assert_eq!(desk.file("plan.md"), written.after);
    let rows = Plan::from(written.after.as_str()).open_rows();
    let ids: Vec<&str> = rows.iter().map(|row| row.id()).collect();
    assert_eq!(
        ids[ids.len() - 2..],
        [pushed.to_string(), planned.to_string()]
    );
    assert_eq!(
        co.note_tasks(&desk.task)?.diff(),
        "",
        "a second call writes nothing"
    );

    let state = |id| -> Outcome<State> { Ok(desk.notes()?.note(id)?.state) };
    let close = |id: NoteId, how: How<'_>| -> Outcome {
        desk.co("manager").finish(
            desk.id(),
            &id.to_string(),
            how,
            None::<&FakeGitHub>,
        )?;
        Ok(())
    };
    let results = [Proof::Link("https://example.org/program".to_owned())];
    let seen = "the program on a saved session: it refuses".parse()?;
    let parts = ["1-6=done".parse()?];
    let program = Done {
        results: &results,
        seen: Some(&seen),
        parts: &parts,
        ..Done::default()
    };
    close(planned, How::Dropped("no program does it"))?;
    assert_eq!(state(planned)?, State::Live);
    close(pushed, How::Done(program))?;
    assert_eq!(state(pushed)?, State::Ended(End::Moved(Ending::Built)));
    let ended = desk
        .notes()?
        .note(pushed)?
        .moved
        .clone()
        .ok_or("who ended it")?;
    assert_eq!(ended.at, AT.parse()?, "the time its write's events record");

    let refused = desk.note(Some("gh pr"), true)?;
    co.note_tasks(&desk.task)?;
    let why = Move::Ended {
        why: Ending::Overturned,
    };
    let now = "2026-12-22T15:00:00+00:00".parse()?;
    desk.line(
        desk.notes()?
            .move_to(
                refused,
                Moving {
                    to: why,
                    because: "a decision says otherwise",
                },
                Signature {
                    by: "reader",
                    at: now,
                },
                &co.config.approvals,
            )?
            .1,
    )?;
    close(refused, How::Done(program))?;
    assert_eq!(
        state(refused)?,
        State::Ended(End::Moved(Ending::Overturned))
    );
    Ok(())
}
