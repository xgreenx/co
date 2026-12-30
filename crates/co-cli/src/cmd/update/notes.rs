//! The notes on what a change of co asks of a company: a merge that brings one asks for its answer, and a version stops at
//! each note that nobody answered.

use std::{
    fmt,
    fs,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::{
    Ancestry as _,
    Env,
    Holds,
    IfThere as _,
    NOTE_ASKS,
    NOTES,
    Refusal,
    Replace as _,
    Sha,
    company::{
        ORIGIN_MAIN,
        PROGRAM_REPOSITORY,
        REPOSITORY,
    },
};
use co_github::{
    Commit,
    Merging,
};
use co_review::merge::{
    Asked,
    Asks,
    MergeRequest,
};
use co_sys::FileLock;

use super::{
    next::Known,
    pin::{
        PIN,
        Pin,
    },
    proofs::{
        Proofs,
        Tried,
    },
};
use crate::git_in::GitIn;

/// What stopped the way so far and what was done about it, in the folder of the trials.
const KNOWN: &str = "known.json";
/// What a call holds as long as it reads and writes [`KNOWN`], and no longer: an answer is kept beside a trial and a watch.
const KNOWN_LOCK: &str = "known.lock";
/// What a call holds as long as it fetches [`HISTORY`].
const HISTORY_LOCK: &str = "history.lock";
/// The history of co's repository, in the same folder.
const HISTORY: &str = "history.git";

/// A note on what a company has to do.
pub(crate) struct Note {
    path: String,
    /// The id that git gives its text.
    blob: String,
    text: String,
}

impl Note {
    /// By what its answer is kept: its path and its text, which stay the same however a merge brings them to main.
    pub(crate) fn key(&self) -> String {
        format!("{}:{}", self.path, self.blob)
    }
}

impl fmt::Display for Note {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.text.trim())
    }
}

/// That a version lies behind the one that main names.
pub(crate) struct Behind {
    pub(crate) version: Commit,
    pub(crate) named: Commit,
}

impl From<Behind> for Refusal {
    fn from(Behind { version, named }: Behind) -> Refusal {
        Refusal::new(format!(
            "{version} lies behind {named}, which main names. `co version back` takes main back to the version before"
        ))
    }
}

/// What this machine keeps of the way of the versions, in the folder of the trials.
pub(crate) struct Kept<'a> {
    /// The main checkout.
    checkout: &'a Path,
    /// The environment git runs with.
    env: &'a Env,
    folder: PathBuf,
}

impl<'a> Kept<'a> {
    /// What the update's folder `builds` holds of it, for the company whose main checkout is `checkout`.
    pub(crate) fn of(checkout: &'a Path, env: &'a Env, builds: &Path) -> Kept<'a> {
        Kept {
            checkout,
            env,
            folder: Proofs::folder_in(builds),
        }
    }

    /// The repository on this machine that holds the main branch of the one `of` is of, fetched now.
    pub(crate) fn history(&self, of: &Commit) -> Result<PathBuf, Refusal> {
        let history = self.folder.join(HISTORY);
        let address = self.address(of)?;
        fs::create_dir_all(&self.folder)
            .map_err(|e| Refusal::new(format!("{}: {e}", self.folder.display())))?;
        let lock = self.locks(HISTORY_LOCK)?;
        if !history.exists() {
            let main = GitIn::of(self.checkout, self.env);
            main.git(&["init", "--quiet", "--bare", &history.display().to_string()])?;
        }
        let there = GitIn::of(&history, self.env);
        there.git(&[
            "fetch",
            "--quiet",
            &address,
            &format!("+refs/heads/{0}:refs/heads/{0}", Commit::MAIN),
        ])?;
        drop(lock);
        Ok(history)
    }

    /// Whether `version` lies behind `named`: that one is another commit and holds it.
    pub(crate) fn is_behind(
        &self,
        version: &Commit,
        named: &Commit,
    ) -> Result<bool, Refusal> {
        if version == named {
            return Ok(false);
        }
        let history = self.history(named)?;
        let holds = GitIn::of(&history, self.env)
            .holds(named.rev.as_str(), version.rev.as_str())
            .map_err(Refusal::of)?;
        Ok(holds == Holds::Yes)
    }

    /// Refused where the merge of `head` into the company's main has it name a version that lies behind the one it names now,
    /// but for the request that `co version back` made.
    fn keeps_version(&self, head: &Sha) -> Result<(), Refusal> {
        let main = GitIn::of(self.checkout, self.env);
        main.fetched()?;
        let address = main.address()?;
        main.git(&[
            "fetch",
            "--quiet",
            "--no-write-fetch-head",
            &address,
            head.as_str(),
        ])?;
        // A branch from before main's last move holds an older pin and does not change it.
        let changed = main.git(&[
            "diff",
            "--name-only",
            "--diff-filter=M",
            &format!("{ORIGIN_MAIN}...{head}"),
            "--",
            PIN,
        ])?;
        if changed.trim().is_empty() {
            return Ok(());
        }
        let pin = |rev: &str| {
            let manifest = main.git(&["show", &format!("{rev}:{PIN}")])?;
            Ok::<_, Refusal>(Pin::of(&manifest).map_err(Refusal::of)?.map(Pin::source))
        };
        let (Some(version), Some(named)) = (pin(head.as_str())?, pin(&ORIGIN_MAIN)?)
        else {
            return Ok(());
        };
        let tried = Tried::of(&self.folder, &version)?;
        if tried.is_some_and(|tried| tried.back && tried.head == *head) {
            return Ok(());
        }
        match self.is_behind(&version, &named)? {
            true => Err(Behind { version, named }.into()),
            false => Ok(()),
        }
    }

    /// Where the repository of `of` is fetched from.
    fn address(&self, of: &Commit) -> Result<String, Refusal> {
        let main = GitIn::of(self.checkout, self.env);
        let address = main.git(&["ls-remote", "--get-url", &of.url()])?;
        Ok(address.trim().to_owned())
    }

    /// The notes that main got or that changed there between `from` and `to`, each with its newest text; those that a release
    /// took away again too.
    pub(crate) fn notes(&self, from: &Commit, to: &str) -> Result<Vec<Note>, Refusal> {
        let history = self.history(from)?;
        let there = GitIn::of(&history, self.env);
        let range = format!("{}..{to}", from.rev);
        // A note of a branch that came by a merge commit counts as that commit's. The newest commit stands first.
        let log = [
            "log",
            "--first-parent",
            "--diff-merges=first-parent",
            "--format=",
        ];
        there.changed_notes(&[&log[..], &[&range]].concat())
    }

    /// The notes that the merge of `head` into main brings or changes.
    fn brought(&self, head: &Commit) -> Result<Vec<Note>, Refusal> {
        let history = self.history(head)?;
        let there = GitIn::of(&history, self.env);
        let main = there.commit(Commit::MAIN)?;
        let rev = head.rev.as_str();
        there.git(&["fetch", "--quiet", &self.address(head)?, rev])?;
        let tree = match Merging::of(&history, main.as_str(), rev).map_err(Refusal::of)? {
            Merging::Clean(tree) => tree,
            Merging::Conflicts { files, .. } => {
                return Err(Refusal::new(format!(
                    "{rev} conflicts with main at {main} in {}",
                    files.join(", ")
                )));
            }
        };
        there.changed_notes(&["diff", main.as_str(), &tree])
    }

    /// The lock on what [`Kept::known`] reads, once no other call holds it.
    pub(crate) fn locks_known(&self) -> Result<FileLock, Refusal> {
        self.locks(KNOWN_LOCK)
    }

    /// The lock `name` of the folder, once no other call holds it.
    fn locks(&self, name: &str) -> Result<FileLock, Refusal> {
        let file = self.folder.join(name);
        FileLock::open(&file)
            .map_err(|e| Refusal::new(format!("{}: {e}", file.display())))
    }

    pub(crate) fn known(&self) -> Result<Known, Refusal> {
        let file = self.folder.join(KNOWN);
        let unread = |why: String| Refusal::new(format!("{}: {why}", file.display()));
        let text = fs::read(&file)
            .if_there()
            .map_err(|e| unread(e.to_string()))?;
        let known = text.map(|text| serde_json::from_slice(&text)).transpose();
        Ok(known
            .map_err(|e| unread(e.to_string()))?
            .unwrap_or_default())
    }

    pub(crate) fn keep_known(&self, known: &Known) -> Result<(), Refusal> {
        let file = self.folder.join(KNOWN);
        let unkept = |why: String| Refusal::new(format!("{}: {why}", file.display()));
        let text = serde_json::to_vec(known).map_err(|e| unkept(e.to_string()))?;
        file.replace_with(&text).map_err(|e| unkept(e.to_string()))
    }
}

impl GitIn<'_> {
    /// The notes that `changes`, a call of git that lists changes, tells as new or changed: each path once, as it is told
    /// first.
    fn changed_notes(&self, changes: &[&str]) -> Result<Vec<Note>, Refusal> {
        let asking = format!("{NOTES}*{NOTE_ASKS}");
        let files = [
            "--no-renames",
            "--diff-filter=AM",
            "--raw",
            "--no-abbrev",
            "-z",
            "--",
            &asking,
        ];
        let told = self.git(&[changes, &files].concat())?;
        let mut words = told.split('\0');
        let mut notes: Vec<Note> = Vec::new();
        while let Some(word) = words.next() {
            // `:<mode> <mode> <id before> <id> <kind>`, then the path; between two commits stands an empty word.
            let Some(ids) = word.trim_start().strip_prefix(':') else {
                continue;
            };
            let (Some(blob), Some(path)) = (ids.split(' ').nth(3), words.next()) else {
                return Err(Refusal::new(format!("git tells no file in {word:?}")));
            };
            if notes.iter().any(|note| note.path == path) {
                continue;
            }
            notes.push(Note {
                path: path.to_owned(),
                blob: blob.to_owned(),
                text: self.git(&["cat-file", "blob", blob])?,
            });
        }
        Ok(notes)
    }
}

/// The question of `co pr merge` about the notes that a merge into co's repository brings. It refuses a merge that takes the
/// company back to an older version, unless `co version back` made the request or the call names the merge it takes back.
pub struct MergeNotes<'a> {
    kept: Kept<'a>,
    /// What was prepared, or who does what once the version serves; none where the call does not say.
    done: Option<&'a str>,
}

impl<'a> MergeNotes<'a> {
    /// The question of a call that says `done`, in the company whose main checkout is `checkout` and whose update works in
    /// `builds`.
    pub fn of(
        (checkout, env, builds): (&'a Path, &'a Env, &Path),
        done: Option<&'a str>,
    ) -> MergeNotes<'a> {
        MergeNotes {
            kept: Kept::of(checkout, env, builds),
            done,
        }
    }
}

impl Asks for MergeNotes<'_> {
    fn lets(&self, request: &MergeRequest) -> Result<Option<Asked>, Refusal> {
        let MergeRequest { pr, sha, .. } = request;
        let refused = |why: String| Refusal::new(format!("{pr} is not merged: {why}"));
        // `--reverts` goes by the owner's yes.
        if pr.repo.as_str().eq_ignore_ascii_case(&REPOSITORY) && request.reverts.is_none()
        {
            self.kept
                .keeps_version(sha)
                .map_err(|why| refused(why.to_string()))?;
        }
        let brings = pr.repo.as_str().eq_ignore_ascii_case(&PROGRAM_REPOSITORY);
        let brought = brings.then(|| {
            self.kept.brought(&Commit {
                repo: pr.repo.clone(),
                rev: sha.clone(),
            })
        });
        let brought = brought.transpose().map_err(|why| {
            refused(format!("what it asks of the company is not known: {why}"))
        })?;
        let asks = brought.filter(|notes| !notes.is_empty());
        match (asks, self.done) {
            (None, None) => Ok(None),
            (None, Some(_)) => Err(refused(
                "it asks nothing of the company, so leave out --done".to_owned(),
            )),
            (Some(notes), Some(done)) => Ok(Some(Asked {
                keys: notes.iter().map(Note::key).collect(),
                done: done.to_owned(),
            })),
            (Some(notes), None) => {
                let notes: Vec<String> = notes.iter().map(Note::to_string).collect();
                Err(refused(format!(
                    "it asks something of the company:\n{}\nAdd --done \"<what you prepared, or who does what once the \
                     version serves>\" to the same call, for this one alone",
                    notes.join("\n")
                )))
            }
        }
    }

    fn keeps(&self, asked: &Asked) -> Result<(), Refusal> {
        let lock = self.kept.locks_known()?;
        let mut known = self.kept.known()?;
        known.answers(asked.keys.iter().cloned(), &asked.done);
        self.kept.keep_known(&known)?;
        drop(lock);
        Ok(())
    }
}
