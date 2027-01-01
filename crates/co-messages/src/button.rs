//! A button on the owner's page: the one act it does, all the owner reads before a press, and what became of the press.
//!
//! The daemon reads a [`Shown`] from GitHub, the page draws it, and a [`Press`] sends back its [`Mark`] alone: a press on
//! a button that does something else since carries another mark. Several pressed at once are a [`list`].
//! What the owner says in words comes as a [`Word`], and starts no button.

use std::{
    fmt,
    iter,
};

use co_core::{
    At,
    TaskId,
};
use co_docker::Wish;
pub use co_github::{
    Act,
    NotAWorkflowFile,
    WorkflowFile,
};
use co_ledger::decisions::RowName;
use serde::{
    Deserialize,
    Serialize,
};
use sha2::{
    Digest,
    Sha256,
};

use crate::{
    button::list::ListPress,
    files::Picked,
    queue::{
        HeldPr,
        SelfMergeSwitch,
    },
    word::{
        Form,
        Word,
    },
};

pub mod fixed;
pub mod list;
mod meaning;

pub use meaning::{
    Buttons,
    Doing,
    Meaning,
};

/// One line of what the owner reads: what it is, and its text as it stands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShownPart {
    /// What it is, in a word or two.
    pub name: String,
    /// Its text.
    pub text: String,
}

impl ShownPart {
    /// The part `name` with `text`.
    pub fn new(name: impl Into<String>, text: impl fmt::Display) -> ShownPart {
        ShownPart {
            name: name.into(),
            text: text.to_string(),
        }
    }
}

/// An act in the owner's words.
trait Told {
    /// The button's words.
    fn words(&self) -> &'static str;
    /// Every part of it, as the owner reads it.
    fn facts(&self) -> Vec<ShownPart>;
}

impl Told for Act {
    fn words(&self) -> &'static str {
        match self {
            Act::Merge { .. } => "Merge",
            Act::Approve { .. } => "Approve",
            Act::Comment { .. } => "Write the comment",
            Act::StartWorkflow { .. } => "Start the workflow",
            Act::Rerun { .. } => "Run it again",
            Act::Cancel { .. } => "End the run",
            Act::ApproveRun { .. } => "Let it run",
            Act::PublishRelease { .. } => "Publish the release",
        }
    }

    fn facts(&self) -> Vec<ShownPart> {
        match self {
            Act::Merge {
                pr,
                head,
                base,
                how,
                approves,
            } => {
                let approval = approves.then(|| {
                    ShownPart::new("Your approval", "this press gives it, then merges")
                });
                let facts = [
                    ShownPart::new("Pull request", pr),
                    ShownPart::new("Commit", head),
                    ShownPart::new("Goes into", base),
                    ShownPart::new("Merged", how),
                ];
                facts.into_iter().chain(approval).collect()
            }
            Act::Approve { pr, head } => vec![
                ShownPart::new("Pull request", pr),
                ShownPart::new("Commit", head),
            ],
            Act::Comment { pr, text, .. } => vec![
                ShownPart::new("Pull request", pr),
                ShownPart::new("Text", text),
            ],
            Act::StartWorkflow {
                repo,
                workflow,
                branch,
                head,
                inputs,
            } => {
                let facts = [
                    ShownPart::new("Repository", repo),
                    ShownPart::new("Workflow", workflow),
                    ShownPart::new("Branch", branch),
                    ShownPart::new("Commit", head),
                ];
                let inputs = inputs
                    .iter()
                    .map(|(name, value)| ShownPart::new(format!("Input {name}"), value));
                facts.into_iter().chain(inputs).collect()
            }
            Act::Rerun { run, attempt, head } => vec![
                ShownPart::new("Run", run),
                ShownPart::new("Attempt that ended", attempt),
                ShownPart::new("Commit", head),
            ],
            Act::Cancel { run, attempt, head } => vec![
                ShownPart::new("Run", run),
                ShownPart::new("Attempt that runs", attempt),
                ShownPart::new("Commit", head),
            ],
            Act::ApproveRun {
                run,
                attempt,
                environment,
                head,
            } => vec![
                ShownPart::new("Run", run),
                ShownPart::new("Attempt", attempt),
                ShownPart::new("Environment", environment),
                ShownPart::new("Commit", head),
            ],
            Act::PublishRelease {
                repo,
                release,
                tag,
                head,
                title,
                prerelease,
                text,
                files,
            } => {
                let facts = [
                    ShownPart::new("Repository", repo),
                    ShownPart::new("Draft", release),
                    ShownPart::new("Tag", tag),
                    ShownPart::new("Commit", head),
                    ShownPart::new("Title", title),
                    ShownPart::new(
                        "Marked as",
                        if *prerelease {
                            "a pre-release"
                        } else {
                            "a full release"
                        },
                    ),
                    ShownPart::new("Text", text),
                ];
                let files = files
                    .iter()
                    .map(|(name, digest)| ShownPart::new(format!("File {name}"), digest));
                facts.into_iter().chain(files).collect()
            }
        }
    }
}

/// All the owner reads before a press. A page draws the words and the facts, and needs to know no act.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shown {
    /// What a press does.
    pub act: Act,
    /// The button's words.
    pub words: String,
    /// Every part of the act, then what else GitHub says, as the author and the title of a pull request.
    pub facts: Vec<ShownPart>,
    /// What is good to know before, as a red check: it stops nothing.
    pub notes: Vec<String>,
    /// Whether a press on it takes the owner's passkey where it comes over the internet.
    #[serde(default)]
    pub passkey: bool,
    /// When its last press failed; none where none did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed: Option<At>,
}

/// The digest of what a press does.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Mark(String);

impl Mark {
    /// The mark of `read`: another one as soon as any part of that differs.
    pub fn of(read: &impl Serialize) -> Result<Mark, serde_json::Error> {
        Ok(Mark(hex::encode(Sha256::digest(serde_json::to_vec(read)?))))
    }

    /// The mark of a button that does `act` and whose last press failed at `failed`: another one for another act, and
    /// after a press that failed, so that the press before, sent twice, starts nothing.
    pub(crate) fn of_button(
        act: &Act,
        failed: Option<At>,
    ) -> Result<Mark, serde_json::Error> {
        Mark::of(&(act, failed))
    }
}

impl fmt::Display for Mark {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The fact that tells what follows a press.
const DOES: &str = "What it does";

impl Shown {
    /// What follows a press, in plain words.
    pub fn does(&self) -> Option<&str> {
        let does = self.facts.iter().rfind(|fact| fact.name == DOES);
        does.map(|fact| &*fact.text)
    }

    /// `act` in words, with what else GitHub says of it in `more`, and what it does as `meaning` tells, where somebody wrote
    /// that down. An act that nobody wrote down takes the passkey.
    pub fn of(
        act: Act,
        more: Vec<ShownPart>,
        meaning: Option<Meaning>,
        notes: Vec<String>,
    ) -> Shown {
        let mut facts = act.facts();
        facts.extend(more);
        let Meaning { says, passkey } = meaning.unwrap_or_else(|| Meaning {
            says: "We have no description of what this does. Ask before you press."
                .to_owned(),
            passkey: true,
        });
        facts.push(ShownPart::new(DOES, says));
        Shown {
            words: act.words().to_owned(),
            act,
            facts,
            notes,
            passkey,
            failed: None,
        }
    }

    /// `act` in words before GitHub said anything of it. Its mark is the one it has after. What it reaches is not known yet, so
    /// it takes the passkey.
    pub fn unread(act: Act) -> Shown {
        Shown {
            words: act.words().to_owned(),
            facts: act.facts(),
            act,
            notes: vec!["We are still checking this with GitHub. If you press now, we check first.".to_owned()],
            passkey: true,
            failed: None,
        }
    }

    /// Each text of it.
    pub fn texts(&self) -> impl Iterator<Item = &str> {
        let facts = self
            .facts
            .iter()
            .flat_map(|part| [part.name.as_str(), &part.text]);
        let notes = self.notes.iter().map(String::as_str);
        [self.words.as_str()].into_iter().chain(facts).chain(notes)
    }

    /// Its mark. What else the owner reads, as a note, changes none.
    pub fn mark(&self) -> Result<Mark, serde_json::Error> {
        Mark::of_button(&self.act, self.failed)
    }
}

/// What a press counts for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Grade {
    /// Every act: it came from the owner's own network, or with the passkey.
    #[default]
    Full,
    /// An act that does not take the passkey.
    Click,
}

impl Grade {
    /// Whether it is enough for what `shown` does.
    pub(crate) fn is_enough_for(self, shown: &Shown) -> bool {
        match self {
            Grade::Full => true,
            Grade::Click => !shown.passkey,
        }
    }

    pub(crate) fn is_full(&self) -> bool {
        *self == Grade::Full
    }
}

/// A press: the item it stands at, and what its button did when it was read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Press {
    /// The item's number on the owner's list.
    pub item: u32,
    /// The mark of the button.
    pub mark: Mark,
    /// Read and ignored: a page that was open before the last update still sends it.
    #[serde(default, skip_serializing)]
    pub again: bool,
}

/// All a page can send: one press each, or one word. A press names the item it is about, so one on an old page moves no
/// other item.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "send", rename_all = "snake_case", deny_unknown_fields)]
pub enum Sent {
    /// The sentence of a word, as the owner reads it before it goes; nothing is written down.
    Ask {
        /// The word.
        word: Word,
        /// The files it carries.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        files: Vec<Picked>,
    },
    /// A word, once its sentence was read.
    Word(Form),
    /// One button.
    Press(Press),
    /// Several at once.
    PressList(ListPress),
    /// Run the item a list stopped at, as the owner has read it now, then the rest.
    GoOn {
        /// The list's number.
        list: u32,
        /// The press on that item.
        press: Press,
    },
    /// Leave the item a list stopped at and run the rest.
    Skip {
        /// The list's number.
        list: u32,
        /// The item it stopped at.
        item: u32,
    },
    /// Take back a press that waits: its act is not started any more.
    TakeBack {
        /// The item it stands at.
        item: u32,
    },
    /// Delete what the owner read of the kinds chosen, as far as it may still go.
    FreeDisk {
        /// The mark of each kind, as it was read.
        marks: Vec<Mark>,
    },
    /// Measure the disk anew.
    MeasureDisk,
    /// Hold the machine that Docker runs in, or let it go.
    Docker {
        /// Which of the two.
        wish: Wish,
    },
    /// Let complete merge lines merge by themselves, or none.
    SelfMerge {
        /// Which of the two.
        switch: SelfMergeSwitch,
    },
    /// The talk of a task, or that at one row of its plan, was shown up to an entry.
    Seen {
        /// The task.
        task: TaskId,
        /// The row; none for the whole talk.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        row: Option<RowName>,
        /// The place of the newest entry shown, as `page.talk` names it.
        place: String,
    },
    /// Start no more of a list. What runs now runs to its end.
    End {
        /// The list's number.
        list: u32,
    },
}

impl Sent {
    /// The mark of all that a passkey is asked for once: a button's, or that of all the picks of a list; none where nothing
    /// is pressed.
    pub fn mark(&self) -> Result<Option<Mark>, serde_json::Error> {
        match self {
            Sent::Press(press) | Sent::GoOn { press, .. } => Ok(Some(press.mark.clone())),
            Sent::PressList(press) => Mark::of(press).map(Some),
            // What merges from there on, nobody presses any more; ending it takes a click alone.
            Sent::SelfMerge {
                switch: SelfMergeSwitch::On,
            } => Mark::of(self).map(Some),
            Sent::Ask { .. }
            | Sent::Word(_)
            | Sent::Skip { .. }
            | Sent::TakeBack { .. }
            | Sent::FreeDisk { .. }
            | Sent::MeasureDisk
            | Sent::Docker { .. }
            | Sent::SelfMerge {
                switch: SelfMergeSwitch::Off,
            }
            | Sent::Seen { .. }
            | Sent::End { .. } => Ok(None),
        }
    }

    /// The items it is about.
    pub fn items(&self) -> Vec<u32> {
        match self {
            Sent::Press(press) | Sent::GoOn { press, .. } => vec![press.item],
            Sent::PressList(press) => press.items.iter().map(|pick| pick.item).collect(),
            Sent::Skip { item, .. } | Sent::TakeBack { item } => vec![*item],
            Sent::Ask { .. }
            | Sent::Word(_)
            | Sent::FreeDisk { .. }
            | Sent::MeasureDisk
            | Sent::Docker { .. }
            | Sent::SelfMerge { .. }
            | Sent::Seen { .. }
            | Sent::End { .. } => Vec::new(),
        }
    }
}

/// What the owner can press now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ready {
    /// What the owner reads.
    pub shown: Box<Shown>,
    /// Its mark.
    pub mark: Mark,
}

/// How the last press of a button failed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LastFailure {
    /// When.
    pub at: At,
    /// What GitHub answered.
    pub why: String,
    /// The page on GitHub that shows it, where there is one.
    pub link: Option<String>,
}

impl LastFailure {
    /// What it says, its link among it.
    fn texts(&self) -> impl Iterator<Item = &str> {
        iter::once(&self.why).chain(&self.link).map(String::as_str)
    }
}

/// Where a button stands. An act has ended when what it started has: a workflow is done once its run succeeded.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "snake_case", deny_unknown_fields)]
pub enum Stand {
    /// It can be pressed.
    Ready(Ready),
    /// It can't be pressed.
    Stopped {
        /// Why not, one reason each.
        why: Vec<String>,
    },
    /// Members hold what it merges: it can be pressed once the last hold is lifted.
    Held {
        /// Each hold.
        by: Vec<HeldPr>,
        /// What else keeps it from being pressed, one reason each.
        why: Vec<String>,
        /// How its last press failed; none where none did.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        failed: Option<LastFailure>,
    },
    /// It was pressed in a list and waits for its turn there.
    Listed {
        /// The list's number.
        list: u32,
    },
    /// It was pressed, and its act runs.
    Pressed {
        /// When.
        at: At,
        /// The page on GitHub to follow it on, once there is one.
        link: Option<String>,
        /// What it waits for before it goes on; none for one that runs.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        waits: Option<String>,
    },
    /// Its act is done.
    Done {
        /// When.
        at: At,
        /// The page on GitHub that shows it.
        link: String,
    },
    /// Its act failed.
    Failed {
        /// When.
        at: At,
        /// What GitHub answered.
        why: String,
        /// The page on GitHub that shows it, where there is one.
        link: Option<String>,
        /// What a press would do now; none where it can't be pressed again.
        next: Option<Ready>,
    },
    /// It was pressed and nothing says what became of it. It is never pressed again by itself.
    Unanswered {
        /// When it was pressed.
        at: At,
        /// The page on GitHub to look at.
        link: String,
    },
}

impl Stand {
    /// It with `line` read before all else that is good to know, or that keeps it from being pressed.
    pub(crate) fn told(mut self, line: String) -> Stand {
        match &mut self {
            Stand::Ready(Ready { shown, .. })
            | Stand::Failed {
                next: Some(Ready { shown, .. }),
                ..
            } => shown.notes.insert(0, line),
            Stand::Stopped { why } | Stand::Held { why, .. } => why.insert(0, line),
            Stand::Listed { .. }
            | Stand::Pressed { .. }
            | Stand::Done { .. }
            | Stand::Failed { next: None, .. }
            | Stand::Unanswered { .. } => {}
        }
        self
    }

    /// Each text of it, the links among them.
    pub fn texts(&self) -> Vec<&str> {
        match self {
            Stand::Ready(ready) => ready.shown.texts().collect(),
            Stand::Stopped { why } => why.iter().map(String::as_str).collect(),
            Stand::Held { by, why, failed } => {
                let holds = by.iter().flat_map(|hold| [&hold.by, &hold.reason]);
                let failed = failed.iter().flat_map(LastFailure::texts);
                holds.chain(why).map(String::as_str).chain(failed).collect()
            }
            Stand::Listed { .. } => Vec::new(),
            Stand::Pressed { link, waits, .. } => {
                link.iter().chain(waits).map(String::as_str).collect()
            }
            Stand::Done { link, .. } | Stand::Unanswered { link, .. } => vec![link],
            Stand::Failed {
                why, link, next, ..
            } => {
                let next = next.iter().flat_map(|next| next.shown.texts());
                [why.as_str()]
                    .into_iter()
                    .chain(link.as_deref())
                    .chain(next)
                    .collect()
            }
        }
    }
}
