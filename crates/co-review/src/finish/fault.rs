//! What the end of a row puts on the list of gripes: the faults its owner names, and the time its runs waited.

use std::sync::Arc;

use co_core::{
    At,
    MetEnd,
    MetSaid,
    Refusal,
};
use co_ledger::{
    gripes::{
        Counts,
        End,
        GripeError,
        Gripes,
        Mend,
        Minutes,
        Named,
        Naming,
        Standing,
        Which,
    },
    notes::Notes,
};
use co_store::{
    order::Subtask,
    roster::Directory,
    store::Write,
    task::Task,
};
use jiff::SignedDuration;

use super::met::{
    Asked,
    Saying,
};
use crate::company::{
    Company,
    CompanyError,
};

/// Whom the list names for what `co` puts there.
const CO: &str = "co";
/// The gripe under which `co` counts the time that runs waited.
const WAITS: &str = "waits in the queue of runs";
/// How many near gripes a refusal shows for one fault.
const NEAR: usize = 3;

/// `time` in whole minutes; none under one.
fn minutes(time: SignedDuration) -> Option<Minutes> {
    let whole = u32::try_from(time.as_mins()).ok()?;
    (whole > 0).then_some(Minutes(whole))
}

/// Who says what of the things that went wrong in its work.
pub(crate) struct Speaker<'a> {
    /// The member's name.
    pub(crate) by: &'a str,
    /// The row it worked on; none for a review.
    pub(crate) row: Option<Subtask>,
    /// The tasks of the store.
    pub(crate) tasks: &'a [Arc<Task>],
    /// What waits for its answers, as a sentence.
    pub(crate) waits: &'a str,
}

impl Company<'_> {
    /// What `speaker` said of each that was `asked`, as the task's log records it. A note is one it
    /// wrote, and a fault goes on the list of gripes by `write`. Refused with the gripes near a fault, while it has not
    /// said whether one of them is meant.
    pub(crate) fn said(
        &self,
        write: &mut Write<'_>,
        speaker: &Speaker<'_>,
        asked: Asked,
    ) -> Result<Vec<MetEnd>, CompanyError> {
        let mut answers = asked.answers().peekable();
        if answers.peek().is_none() {
            return Ok(Vec::new());
        }
        let roster = self.store.roster()?;
        let directory = Directory::of(speaker.tasks.iter().map(Arc::as_ref), &roster);
        let closed = self.build.closed_tasks()?;
        let shows = |id: &str| {
            let mut tasks = speaker.tasks.iter();
            closed.named(id).is_none()
                || tasks
                    .find(|task| task.id == id)
                    .is_some_and(|task| directory.shows(task, &self.session, &closed))
        };
        let mut ends = Vec::new();
        let mut near = String::new();
        for (number, met, saying) in answers {
            let what = met.to_string();
            let (which, text) = match saying {
                Saying::Note(note) => {
                    self.wrote(&Notes::of(write)?, note)?;
                    let said = MetSaid::Note(note);
                    ends.push(MetEnd { what, said });
                    continue;
                }
                Saying::Once(why) => {
                    self.clean(&why)?;
                    let said = MetSaid::Once(why);
                    ends.push(MetEnd { what, said });
                    continue;
                }
                Saying::Gripe(id) => (Which::Same(id), None),
                Saying::Fault(line) => (Which::Unsaid, Some(line)),
                Saying::New(line) => (Which::New, Some(line)),
            };
            let gripes = Gripes::of(write)?.shown(shows);
            let text = match (which, text) {
                (Which::Same(id), _) => {
                    let mut held = gripes.by_cost().into_iter();
                    let same = held.find(|gripe| gripe.id == id);
                    same.ok_or(GripeError::Unknown(id))
                        .map_err(Refusal::from)?
                        .text()
                        .to_owned()
                }
                (_, text) => text.unwrap_or_default(),
            };
            let naming = Naming {
                at: At::from(write.now()),
                by: speaker.by.to_owned(),
                row: speaker.row.clone(),
                text,
                minutes: minutes(met.took),
                counts: None,
            };
            let named = gripes.name(which, naming, &self.config.approvals, |subtask| {
                Mend::of(write, subtask)
            });
            match named.map_err(Refusal::from)? {
                Named::Recorded { gripe, line } => {
                    write.add_rows(&[line], "gripe")?;
                    let said = MetSaid::Fault(gripe.id);
                    ends.push(MetEnd { what, said });
                }
                Named::Near(held) => {
                    near += &format!("\n{number}. {what}");
                    for gripe in held.into_iter().take(NEAR) {
                        near += &format!("\n   {}: {}", gripe.id, gripe.text());
                    }
                }
            }
        }
        if near.is_empty() {
            return Ok(ends);
        }
        Err(Refusal::new(format!(
            "{} Is a fault you name one of these on the list already?{near}\nSend it again \
             with `--met \"<number>=G-…\"` for one of them, or with `--met \"<number>=new fault <one line>\"` for none.",
            speaker.waits,
        ))
        .into())
    }

    /// Counts the time that a row's runs `waited` for their turn, on the one gripe that `co` keeps of it. A no or a
    /// decision that ended it holds; after a mend that is done it opens again.
    pub(crate) fn count_waits(
        &self,
        write: &mut Write<'_>,
        waited: SignedDuration,
    ) -> Result<(), CompanyError> {
        let Some(minutes) = minutes(waited) else {
            return Ok(());
        };
        let gripes = Gripes::of(write)?;
        let own = gripes.by_cost().into_iter().find(|gripe| {
            let mut named = gripe.named.iter();
            // A line that an earlier co wrote says by its text alone what it counts.
            named.any(|one| {
                one.counts == Some(Counts::Queue) || one.by == CO && one.text == WAITS
            })
        });
        if let Some(gripe) = own
            && let Standing::Ended(End::No { .. } | End::Decision { .. }) =
                gripe.standing(|subtask| Mend::of(write, subtask))?
        {
            return Ok(());
        }
        let naming = Naming {
            at: At::from(write.now()),
            by: CO.to_owned(),
            row: None,
            text: WAITS.to_owned(),
            minutes: Some(minutes),
            counts: Some(Counts::Queue),
        };
        let which = own.map_or(Which::New, |gripe| Which::Same(gripe.id));
        let named = gripes.name(which, naming, &self.config.approvals, |subtask| {
            Mend::of(write, subtask)
        });
        if let Named::Recorded { line, .. } = named.map_err(Refusal::from)? {
            write.add_rows(&[line], "gripe")?;
        }
        Ok(())
    }
}
