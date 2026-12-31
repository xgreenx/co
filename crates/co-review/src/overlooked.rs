//! What a member's own reviews missed, which it is asked about after its next one: what keeps the review after that
//! from missing it.

use std::{
    collections::BTreeSet,
    fmt,
    ptr,
    sync::Arc,
};

use co_core::{
    Body,
    Decision,
    Refusal,
    ReviewsJudged,
    Tags,
    TaskId,
    Trigger,
    Verdict,
};
use co_store::{
    roster::Directory,
    task::{
        Given,
        Listing,
        TAKE_BACK,
        Task,
        Tasks as _,
    },
};
use jiff::{
    SignedDuration,
    Timestamp,
};

use crate::{
    company::{
        Company,
        CompanyError,
    },
    finish::{
        MetAnswer,
        fault::Speaker,
        met::Asked,
    },
    hindsight::{
        Met,
        What,
    },
};

/// The most that one review asks about.
const MOST: usize = 3;
/// How long after it showed a miss is asked about.
const RECENT: SignedDuration = SignedDuration::from_hours(24);
/// The most characters of a finding that are shown.
const SHOWN: usize = 200;

/// What a member's reviews missed and nobody answered for: printed after its review, it is owed with the next.
pub struct Overlooked(Asked);

impl fmt::Display for Overlooked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0.answered() {
            return Ok(());
        }
        writeln!(
            f,
            "Your reviews missed something:{}\nFor each, what keeps the next review from it? A note you wrote (`co memory \
             propose`), a fault in one line for the list of gripes, or why it was a single case. Say it with your next \
             verdict: co verdict …{}",
            self.0,
            self.0.lacks()
        )
    }
}

/// A finding in one line.
trait OneLine {
    /// What a finding says, in one line of [`SHOWN`] characters.
    fn one_line(&self) -> String;
}

impl OneLine for Tags {
    fn one_line(&self) -> String {
        let words: Vec<&str> = self.text.split_whitespace().collect();
        let text = words.join(" ");
        let mut shown: String = text.chars().take(SHOWN).collect();
        if shown.len() < text.len() {
            shown.push('…');
        }
        shown
    }
}

/// What the reviews of a task missed.
trait Missed {
    /// What the reviews of `own` missed, as it showed from `since` to `until`, each with when.
    fn missed(
        &self,
        own: &str,
        since: Timestamp,
        until: Timestamp,
    ) -> Vec<(Timestamp, Met)>;
}

impl Missed for Task {
    fn missed(
        &self,
        own: &str,
        since: Timestamp,
        until: Timestamp,
    ) -> Vec<(Timestamp, Met)> {
        let given: Vec<Given<'_>> = self
            .verdicts()
            .filter(|given| given.body.beside.is_none())
            .collect();
        let mut found = Vec::new();
        for (place, no) in given.iter().enumerate() {
            let at = Timestamp::from(no.at);
            let Some(pr) = no.body.subject.of(self).link() else {
                continue;
            };
            if at < since || at > until || no.body.decision != Decision::Changes {
                continue;
            }
            // An author's word on its own work is no review; what it said before the change was its own is one.
            let thread = self.thread(&pr.into());
            let is_own = |mine: &Verdict| {
                let mut own = thread.iter().filter(|entry| entry.is_own());
                own.any(|entry| entry.verdict().is_some_and(|given| ptr::eq(given, mine)))
            };
            let before = given[..place].iter().rev().filter(|mine| {
                self.member_id(mine.session) == own
                    && mine.body.subject.of(self).link() == Some(pr)
                    && mine.body.role == no.body.role
                    && !is_own(mine.body)
            });
            let standing = before.take_while(|mine| {
                mine.body.decision == Decision::Approve && mine.body.sha == no.body.sha
            });
            // The first yes of those in a row: the same one said again stands no shorter.
            let Some(first) = standing.last() else {
                continue;
            };
            let pr = pr.clone();
            let by = self.member_id(no.session);
            let what = if by == own {
                // The reviewer read the thread once its yes was recorded, and mends that.
                if at <= Timestamp::from(first.at) + TAKE_BACK {
                    continue;
                }
                What::OwnBack { pr }
            } else {
                let mut findings = no.body.findings.iter();
                let Some(real) =
                    findings.find(|finding| finding.trigger == Trigger::Realistic)
                else {
                    continue;
                };
                let (by, finding) =
                    (self.reviewer(by, no.body).to_owned(), real.one_line());
                What::Overlooked { pr, by, finding }
            };
            let took = SignedDuration::ZERO;
            found.push((at, Met { what, took }));
        }
        found
    }
}

/// What [`Company::judge_reviews`] read and did.
pub struct ReviewsRead {
    /// The tasks, as they were before it.
    pub tasks: Listing,
    /// Whether it recorded answers: what is still open has other numbers then.
    pub is_recorded: bool,
}

impl Company<'_> {
    /// What the reviews of `own` in `tasks` missed by `until`, the newest first. Each once: nothing it answered for, on
    /// whichever task, and nothing of a closed one, whose words stay with its members.
    fn owed(
        &self,
        tasks: &[Arc<Task>],
        own: &str,
        until: Timestamp,
    ) -> Result<Vec<Met>, CompanyError> {
        let closed = self.build.closed_tasks()?;
        let mut said = BTreeSet::new();
        let mut found = Vec::new();
        for task in tasks {
            for event in &task.events {
                if let Body::ReviewsJudged(judged) = &event.body
                    && task.member_id(&event.session) == own
                {
                    said.extend(judged.met.iter().map(|end| end.what.clone()));
                }
            }
            if closed.named(&task.id).is_none() {
                found.extend(task.missed(own, until - RECENT, until));
            }
        }
        found.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
        let open = found.into_iter().map(|(_, met)| met);
        Ok(open
            .filter(|met| said.insert(met.to_string()))
            .take(MOST)
            .collect())
    }

    /// What this session's member has to say of its reviews with its next verdict.
    pub fn overlooked(&self) -> Result<Overlooked, CompanyError> {
        let directory = Directory::load(self.store)?;
        let own = directory.member(&self.session).unwrap_or(&self.session.id);
        let tasks = self.store.tasks()?.tasks;
        let owed = self.owed(&tasks, own, self.store.now())?;
        Ok(Overlooked(Asked::of(owed, &[])?))
    }

    /// How often what the reviews of this session's member missed was numbered anew, on whichever task: with each verdict that it
    /// gave, and with each answer that [`Company::judge_reviews`] recorded, also before a verdict that was then refused.
    pub fn misses_numbered(&self) -> Result<usize, CompanyError> {
        let directory = Directory::load(self.store)?;
        let own = directory.member(&self.session).unwrap_or(&self.session.id);
        let tasks = self.store.tasks()?.tasks;
        let numbered = tasks.iter().map(|task| {
            let given = task
                .verdicts()
                .filter(|given| task.member_id(given.session) == own);
            let answered = task.events.iter().filter(|event| {
                matches!(event.body, Body::ReviewsJudged(_))
                    && task.member_id(&event.session) == own
            });
            given.count() + answered.count()
        });
        Ok(numbered.sum())
    }

    /// Records in `task_id` what this session's member says of what its reviews had missed by its last verdict, before
    /// its next one. Refused while it has not said it of each. Where it owes nothing, the answers are those of a command
    /// sent again, and nothing is written.
    pub fn judge_reviews(
        &mut self,
        task_id: &TaskId,
        answers: &[MetAnswer],
    ) -> Result<ReviewsRead, CompanyError> {
        let directory = Directory::load(self.store)?;
        let own = directory
            .member(&self.session)
            .unwrap_or(&self.session.id)
            .to_owned();
        let listing = self.store.tasks()?;
        let tasks = &listing.tasks;
        let last = tasks.iter().filter_map(|task| {
            let mut given = task.verdicts().rev();
            given
                .find(|given| task.member_id(given.session) == own)
                .map(|given| given.at)
        });
        let Some(last) = last.max() else {
            return Ok(ReviewsRead {
                tasks: listing,
                is_recorded: false,
            });
        };
        let owed = self.owed(tasks, &own, last.into())?;
        if owed.is_empty() {
            return Ok(ReviewsRead {
                tasks: listing,
                is_recorded: false,
            });
        }
        let asked = Asked::of(owed, answers)?;
        if !asked.answered() {
            return Err(Refusal::new(format!(
                "no verdict is recorded yet. Your reviews missed something, as you read after your last one:{asked}\nSay \
                 of each what keeps the next review from it, and send the command again with{}",
                asked.lacks()
            ))
            .into());
        }
        let store = self.store;
        store.write(|write| {
            let speaker = Speaker {
                by: directory.label(&own),
                row: None,
                tasks,
                waits: "no verdict is recorded yet.",
            };
            let met = self.said(write, &speaker, asked.clone())?;
            self.append(write, task_id.as_str(), ReviewsJudged { met }.into(), None)?;
            Ok::<_, CompanyError>(())
        })?;
        Ok(ReviewsRead {
            tasks: listing,
            is_recorded: true,
        })
    }
}
