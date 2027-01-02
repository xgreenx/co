//! What a change did to the code, as the checks of both its ends ask about it.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    path::Path,
    time::Duration,
};

use co_callers::{
    Change,
    CommitCode,
    Hunk,
    RustItems,
};
use co_core::{
    Sha,
    SteadyGit,
    WrittenOut,
};
use co_intents::{
    Came,
    CrateFacts,
    Replaced,
    Touched,
    TouchedFile,
    Unseen,
    Why,
};
use co_run::{
    LentError,
    LentRepo,
};

/// How long git has for each question.
const GIT: Duration = Duration::from_secs(10);
/// The most bytes that the lines of a change take.
const MOST_LINES: u64 = 64 * 1024 * 1024;

/// What a change did, as the facts of both ends name it.
pub trait Between: Sized {
    /// From one commit of the repository at `folder` to another, each with its facts. Git has [`GIT`] for each question.
    fn between(
        base: (&Sha, &CommitCode),
        head: (&Sha, &CommitCode),
        folder: &Path,
    ) -> Result<Self, LentError>;
}

impl Between for Touched {
    fn between(
        (base, before): (&Sha, &CommitCode),
        (head, now): (&Sha, &CommitCode),
        folder: &Path,
    ) -> Result<Touched, LentError> {
        let runner = SteadyGit::default();
        let lent = LentRepo::empty(&runner, GIT)?;
        let (lent, _) = lent.borrows_of(folder)?;
        let lent = lent.at_most("the lines that the change touches", MOST_LINES);
        let told = |words: &[&str]| -> Result<String, LentError> {
            let done = lent.git(words)?.checked()?;
            Ok(String::from_utf8_lossy(&done.stdout).into_owned())
        };
        let rust: &[&str] = &[":(top,glob)**/*.rs"];
        let diff = told(&[&Change::asked(base, head)[..], rust].concat())?;
        let change = Change::read_all(&diff);
        let stays = change.files.iter().filter(|(_, hunks)| !hunks.gone);
        let stays: Vec<&str> = stays.map(|(file, _)| file.as_ref()).collect();
        let asked: Vec<(&Sha, &str)> = stays.iter().map(|file| (head, *file)).collect();
        let texts = lent.texts(&asked)?;
        let texts = texts.into_iter().map(Option::unwrap_or_default);
        let texts: BTreeMap<&str, String> = stays.into_iter().zip(texts).collect();
        let files = change.files.iter().map(|(file, hunks)| {
            let text = texts.get(file.as_ref()).map_or("", String::as_str);
            let touched = TouchedFile {
                parts: hunks.parts.iter().map(Hunk::replaced).collect(),
                items: RustItems::of(text).0,
                came: match (hunks.is_new, hunks.gone) {
                    (true, _) => Came::New,
                    (_, true) => Came::Gone,
                    _ => Came::Stayed,
                },
            };
            (file.to_string(), touched)
        });
        let kept =
            |commit: &Sha| told(&["ls-tree", "-r", "-z", "--name-only", commit.as_str()]);
        let kept = [kept(base)?, kept(head)?];
        let kept: BTreeSet<&str> = kept.iter().flat_map(|all| all.split('\0')).collect();
        let named = before.crates.iter().chain(&now.crates);
        let named = named.flat_map(CrateFacts::files);
        Ok(Touched {
            files: files.collect(),
            unkept: named
                .filter(|file| !kept.contains(file))
                .map(str::to_owned)
                .collect(),
        })
    }
}

trait Replaces {
    /// The lines that it replaces.
    fn replaced(&self) -> Replaced;
}

impl Replaces for Hunk<'_> {
    fn replaced(&self) -> Replaced {
        Replaced {
            old: self.old.clone(),
            new: self.new.clone(),
        }
    }
}

/// What no facts of a commit tell of.
pub trait Misses {
    /// The crates whose code is not there.
    fn unseen(&self) -> impl Iterator<Item = Unseen>;
}

impl Misses for CommitCode {
    fn unseen(&self) -> impl Iterator<Item = Unseen> {
        self.missing.iter().map(|one| Unseen {
            file: WrittenOut(&one.root).in_line(),
            lines: None,
            name: None,
            why: Why::NoFacts(WrittenOut(&one.why).in_line()),
            words: BTreeSet::new(),
        })
    }
}
