//! What stands on a request, its comments and its thread, that the conversation of its reader has not yet: as much as one output
//! holds.

use std::{
    cmp::Reverse,
    collections::BTreeSet,
    fmt,
    fs,
    io::Write,
    path::PathBuf,
    process::ExitCode,
};

use clap::Args;
use co_core::{
    At,
    Beginning as _,
    ChangeName,
    DecisionId,
    IfThere as _,
    NamesChange as _,
    PullRequestRef,
    Refusal,
};
use co_github::{
    GitHub,
    Note,
    Words,
};
use co_messages::queue::QueueCheck;
use co_review::{
    findings::Findings,
    verdict::Reviewer,
};
use co_store::{
    store::Store,
    task::Task,
};

use super::verdict::{
    Leaves,
    Undecided,
};
use crate::{
    Checked,
    Command,
    Context,
    cmd::{
        hook::{
            post::Conversation,
            seen::Seen,
        },
        msg::Print as _,
    },
};

/// One comment or one entry of the thread.
struct Told {
    part: Part,
    /// When it was written.
    at: At,
    /// Its first line, which no other one has.
    heading: String,
    text: String,
}

impl Told {
    /// What a person wrote on the request.
    fn note(note: &Note, part: Part) -> Told {
        Told {
            part,
            at: note.since(),
            heading: note.heading(),
            text: Words(note).to_string(),
        }
    }
}

/// Where its reader finds it, in this order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Part {
    /// Before all others: a person's words, or a decision of the owner, on a file that a finding stands at.
    OnFinding,
    /// What people of the repository wrote.
    Comments,
    /// The thread.
    Thread,
}

/// Which of them stay where not all fit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Keeps {
    /// Of each part the oldest.
    Oldest,
    /// The newest of all: the longest thread of a coworker ends with what they ask now.
    Newest,
}

/// What did not fit.
#[derive(Default)]
struct Left {
    /// How many of what people of the repository wrote.
    words: usize,
    /// How many of the thread.
    entries: usize,
}

/// What a reader has not yet, in the order in which it is printed.
pub(crate) struct Latest {
    told: Vec<Told>,
    left: Left,
    keeps: Keeps,
    /// The file of the thread; none where it holds no entry of it.
    thread: Option<PathBuf>,
    /// Where it is written down what the conversation has; none outside of one.
    seen: Option<Seen>,
    /// What did not read, a line each: its reader looks for itself.
    unread: Vec<String>,
}

impl Latest {
    /// The most characters of all that is printed at once: a command's longer output does not stand whole in a conversation.
    const MOST: usize = 25_000;

    /// Of `pr`, for `reviewer`, whose review holds `findings`. What does not read is named: a verdict waits for no answer of
    /// GitHub's.
    pub(crate) fn of(
        (place, store): (&crate::Company<'_>, &Store),
        github: &impl GitHub,
        (pr, reviewer): (&PullRequestRef, &Reviewer),
        findings: &Findings,
    ) -> Result<Latest, Refusal> {
        let mut unread = Vec::new();
        let comments = Latest::notes(place, github, pr, &mut unread)?.into_iter();
        let comments = comments.map(|note| {
            let part = match findings.stand_at(&note.text) {
                true => Part::OnFinding,
                false => Part::Comments,
            };
            Told::note(&note, part)
        });
        let mut told: Vec<Told> = comments.collect();
        let task = &reviewer.task;
        let change = ChangeName::from(pr.clone());
        let named = task
            .first_name(&change.subject())
            .change()
            .unwrap_or(change);
        let thread = store.root().join(&task.id).join(Task::thread_path(&named));
        // The author hears what is asked of it by message.
        if !reviewer.is_author(pr) {
            // It has no file before its first entry.
            let file = fs::read_to_string(&thread).if_there();
            let file = file.unwrap_or_else(|error| {
                unread.push(format!("{} does not read: {error}", thread.display()));
                None
            });
            let file = file.unwrap_or_default();
            let texts = task.thread_texts(&pr.into(), &file).into_iter();
            let others = texts.filter(|(entry, _)| {
                task.voice(entry) != reviewer.voice() || *entry.role() != reviewer.role
            });
            told.extend(others.map(|(entry, text)| {
                let decides = DecisionId::named_in(text).next().is_some();
                Told {
                    part: match decides && findings.stand_at(text) {
                        true => Part::OnFinding,
                        false => Part::Thread,
                    },
                    at: entry.event.at,
                    heading: text.lines().next().unwrap_or_default().to_owned(),
                    text: format!("{}\n\n", text.beginning(Latest::MOST)),
                }
            }));
        }
        let keeps = match task.is_coworkers(pr) {
            true => Keeps::Newest,
            false => Keeps::Oldest,
        };
        Ok(Latest::lacking(
            (place, None),
            (told, unread),
            keeps,
            Some(thread),
        ))
    }

    /// What people of the repository wrote on `pr`, the newest where not all of it fits. Of a conversation that is compacted now,
    /// the marks `stays` name what it keeps.
    pub(crate) fn words(
        place: &crate::Company<'_>,
        github: &impl GitHub,
        pr: &PullRequestRef,
        stays: Option<&BTreeSet<String>>,
    ) -> Result<Latest, Refusal> {
        let mut unread = Vec::new();
        let notes = Latest::notes(place, github, pr, &mut unread)?;
        let told = notes.iter().map(|note| Told::note(note, Part::Comments));
        let told = (told.collect(), unread);
        Ok(Latest::lacking((place, stays), told, Keeps::Newest, None))
    }

    /// What people of the repository wrote on `pr`, without a credential in it. Where it does not read, `unread` says so.
    fn notes(
        place: &crate::Company<'_>,
        github: &impl GitHub,
        pr: &PullRequestRef,
        unread: &mut Vec<String>,
    ) -> Result<Vec<Note>, Refusal> {
        let spoken = github.spoken(pr).unwrap_or_else(|error| {
            unread.push(format!("What people wrote on {pr} does not read: {error}"));
            Vec::new()
        });
        let approvals = &place.config()?.approvals;
        let notes = spoken.into_iter();
        let notes =
            notes.map(|one| one.note.cleaned(|text| approvals.secret(text).is_some()));
        Ok(notes.collect())
    }

    /// Those of `told` that the conversation of `place` has not yet, as many as fit; `stays` as [`Latest::words`] has it.
    fn lacking(
        (place, stays): (&crate::Company<'_>, Option<&BTreeSet<String>>),
        (mut told, unread): (Vec<Told>, Vec<String>),
        keeps: Keeps,
        thread: Option<PathBuf>,
    ) -> Latest {
        let conversation = Conversation::of_env(place.env());
        let seen = conversation.zip(place.home().ok());
        let seen = seen.map(|(conversation, home)| {
            Seen::of(home, &conversation).compacted_to(stays)
        });
        if let Some(seen) = &seen {
            let all: Vec<String> = told.iter().map(|one| one.heading.clone()).collect();
            let has = seen.has_words(&all).unwrap_or_else(|error| {
                tracing::warn!(%error, "what the conversation has of them is not known");
                BTreeSet::new()
            });
            told.retain(|one| !has.contains(&one.heading));
        }
        told.sort_by_key(|one| one.part);
        if keeps == Keeps::Newest {
            told.sort_by_key(|one| Reverse(one.at));
        }
        let mut used = 0;
        let fits = told.iter().take_while(|one| {
            let before = used;
            used += one.text.chars().count();
            // The first one stands alone where it is longer than all may be.
            before == 0 || used <= Latest::MOST
        });
        let fits = fits.count();
        let mut left = Left::default();
        for one in told.drain(fits..) {
            match one.part {
                Part::OnFinding | Part::Comments => left.words += 1,
                Part::Thread => left.entries += 1,
            }
        }
        if keeps == Keeps::Newest {
            told.reverse();
            told.sort_by_key(|one| one.part);
        }
        Latest {
            told,
            left,
            keeps,
            thread,
            seen,
            unread,
        }
    }

    /// Whether there is nothing to say.
    pub(crate) fn is_empty(&self) -> bool {
        self.told.is_empty() && self.unread.is_empty()
    }

    /// The first line of each: what is written down once the conversation has them.
    pub(crate) fn headings(&self) -> impl Iterator<Item = &str> {
        self.told.iter().map(|one| one.heading.as_str())
    }

    /// Writes down that the conversation has them.
    pub(crate) fn is_told(&self) {
        if let Some(seen) = &self.seen
            && let Err(error) = seen.told(self.headings())
        {
            tracing::warn!(%error, "what stands on the request is not noted as told");
        }
    }

    /// What did not fit of the request at `link`, and what prints it.
    pub(crate) fn rest(&self, link: &str) -> String {
        let Left { words, entries } = self.left;
        match (self.keeps, &self.thread) {
            (Keeps::Oldest, Some(thread)) if words + entries > 0 => format!(
                "{} more did not fit: read them on {link} and in {}.\n",
                words + entries,
                thread.display()
            ),
            (Keeps::Oldest, _) => String::new(),
            (Keeps::Newest, thread) => {
                let words = (words > 0).then(|| {
                    format!(
                        "{words} older than these did not fit: `co pr words {link}` prints the next.\n"
                    )
                });
                let entries = thread.as_ref().filter(|_| entries > 0).map(|thread| {
                    format!(
                        "{entries} older of its thread did not fit: read them in {}.\n",
                        thread.display()
                    )
                });
                [words, entries].into_iter().flatten().collect()
            }
        }
    }

    /// Prints it to the reviewer of the request at `link`, whose verdict is recorded and `leaves` that, and what is left to it then.
    pub(crate) fn behind_verdict(
        &self,
        link: &str,
        leaves: Leaves,
        out: &mut dyn Write,
    ) -> Result<Leaves, Refusal> {
        for unread in &self.unread {
            out.print(format_args!(
                "{unread}. Read it yourself: does your verdict stand?\n"
            ))?;
        }
        out.print(self)?;
        if !self.told.is_empty() {
            self.is_told();
            out.print(self.rest(link))?;
        }
        if leaves == Leaves::Undecided {
            out.print(Undecided(link))?;
            return Ok(leaves);
        }
        if self.told.is_empty() {
            return Ok(match self.unread.is_empty() {
                true => leaves,
                false => Leaves::More,
            });
        }
        out.print(format_args!(
            "Your verdict is recorded, and what stands above was not in this conversation. Only where it changes a finding, hand \
             in again: `co verdict {link}` writes the form for that. Else you are done, with no further call.\n"
        ))?;
        Ok(Leaves::More)
    }

    /// The same for a reader of the request at `link` who goes on with it; empty where nothing is new.
    pub(crate) fn ahead(&self, link: &str) -> String {
        let unread: String = self
            .unread
            .iter()
            .map(|unread| format!("{unread}.\n"))
            .collect();
        format!("{unread}{self}{}", self.rest(link))
    }
}

impl fmt::Display for Latest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for part in self.told.chunk_by(|one, next| one.part == next.part) {
            match (part.first().map(|one| one.part), &self.thread) {
                (Some(Part::OnFinding), _) => {
                    writeln!(f, "First, what is said on a file of your findings:")?;
                }
                (Some(Part::Comments), _) => {
                    writeln!(f, "What people of the repository wrote on it:")?;
                }
                (Some(Part::Thread), Some(thread)) => {
                    writeln!(f, "Its thread, {}:", thread.display())?;
                }
                (Some(Part::Thread) | None, _) => {}
            }
            part.iter().try_for_each(|one| f.write_str(&one.text))?;
        }
        Ok(())
    }
}

/// Print what people of the repository wrote on a pull request that this conversation has not yet: the newest that fit, in the
/// order of time. Run again, it prints the next older ones.
#[derive(Debug, Args)]
pub struct WordsArgs {
    /// https://github.com/<owner>/<repo>/pull/<n>
    url: PullRequestRef,
}

impl Command for WordsArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Resolve
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        _checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let place = &ctx.company;
        let github = place.github()?.with_reserve();
        let latest = Latest::words(place, &github, &self.url, None)?;
        if latest.is_empty() {
            ctx.out.print(format_args!(
                "This conversation has all that people of the repository wrote on {}.\n",
                self.url
            ))?;
            return Ok(ExitCode::SUCCESS);
        }
        ctx.out.print(latest.ahead(&self.url.to_string()))?;
        latest.is_told();
        Ok(ExitCode::SUCCESS)
    }
}
