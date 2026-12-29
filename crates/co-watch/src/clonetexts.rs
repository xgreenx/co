//! What the lints find in the texts of a change in a member's clone, whoever wrote them: the command hands the files of its
//! two commits over, and the daemon parses them in the sandbox that reads the requests from outside.

use std::{
    path::{
        Path,
        PathBuf,
    },
    sync::{
        Mutex,
        atomic::AtomicUsize,
    },
    time::Duration,
};

use co_core::{
    CommandRunner,
    System,
    Whole as _,
    daemon::{
        AllWait,
        HeldAsk,
        Route,
        Serves,
    },
};
use co_lints::Linted;
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};
use thiserror::Error;

use crate::{
    lints::{
        LintError,
        Linter,
    },
    pointed::{
        Handed,
        Pointed,
        PointedError,
    },
};

/// The folder of what is handed over for its texts, below that of the members, and of the daemon's copy, below its own.
const TEXTS: &str = "texts";
/// How many commands wait for their texts at once: each holds a thread of the daemon.
const MOST_WAIT: usize = 4;

/// A change of a clone whose texts are read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct CloneTexts(pub Pointed);

impl CloneTexts {
    /// How long a command waits for the answer: a harness ends one that says nothing for two minutes.
    pub const DEADLINE: Duration = Duration::from_secs(105);

    fn handed(&self) -> Handed<'_> {
        Handed {
            change: &self.0,
            top: TEXTS,
        }
    }

    /// Hands it over from `clone`, below `members`.
    pub fn hand_over(
        &self,
        clone: &Path,
        members: &Path,
        runner: &dyn CommandRunner,
    ) -> Result<(), PointedError> {
        self.handed().hand_over(clone, members, runner)
    }
}

/// What the daemon answers of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TextsRead {
    /// It is to be handed over.
    Unknown,
    /// What the lints that parse texts say of it.
    Said(Linted),
}

/// `callers.texts`: what the lints that parse texts say of a change that was handed over.
pub struct TextsRoute;

impl Route for TextsRoute {
    const NAME: &'static str = "callers.texts";
    type Ask = CloneTexts;
    type Answer = TextsRead;
    const WRITES: bool = false;
}

/// Why it gives no answer.
#[derive(Debug, Error)]
pub enum TextsError {
    /// What was handed over does not read.
    #[error(transparent)]
    Pointed(#[from] PointedError),
    /// The lints did not read it.
    #[error(transparent)]
    Lint(#[from] LintError),
    /// Too many are asked at once.
    #[error(transparent)]
    AllWait(#[from] AllWait),
}

/// Answers [`TextsRoute`], one change at a time.
pub struct TextsServed {
    linter: Linter,
    /// The folder of the members' own files.
    members: PathBuf,
    turn: Mutex<()>,
    waiting: AtomicUsize,
}

impl TextsServed {
    /// The one that reads what is handed over below `members` by `linter`. What an earlier daemon left unread goes.
    pub fn of(linter: Linter, members: PathBuf) -> TextsServed {
        for left in Pointed::all_in((&members, TEXTS), Timestamp::now()) {
            if let Err(error) = CloneTexts(left).handed().let_go(&members) {
                tracing::warn!(%error, "what a command handed over for its texts stays");
            }
        }
        TextsServed {
            linter,
            members,
            turn: Mutex::default(),
            waiting: AtomicUsize::default(),
        }
    }

    /// Whether `texts` was handed over. The look takes away what a killed command left as it packed.
    fn holds(&self, texts: &CloneTexts) -> bool {
        Pointed::all_in((&self.members, TEXTS), Timestamp::now()).contains(&texts.0)
    }
}

impl Serves for TextsServed {
    type Route = TextsRoute;
    type Error = TextsError;

    fn serve(&self, texts: CloneTexts) -> Result<TextsRead, TextsError> {
        // The command hands it over then, so it hears that at once.
        if !self.holds(&texts) {
            return Ok(TextsRead::Unknown);
        }
        let held = HeldAsk::of(&self.waiting, MOST_WAIT)?;
        let turn = self.turn.lock().whole();
        // The one before may have been the same.
        if !self.holds(&texts) {
            return Ok(TextsRead::Unknown);
        }
        let git_dir = self.linter.state.join(TEXTS).join("copy.git");
        let copied = texts
            .handed()
            .copied(&self.members, git_dir, &System::default());
        // The copy alone is read from here on, and one that does not read comes no second time.
        texts.handed().let_go(&self.members)?;
        let copy = copied?;
        let ends = (&texts.0.base, &texts.0.head);
        let said = self.linter.of_copy(&copy.git_dir, ends)?;
        drop(copy);
        drop(turn);
        drop(held);
        Ok(TextsRead::Said(said))
    }
}
