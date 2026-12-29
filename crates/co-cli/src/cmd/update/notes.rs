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
    Env,
    IfThere as _,
    NOTE_ASKS,
    NOTES,
    Refusal,
    Replace as _,
    Sha,
    company::PROGRAM_REPOSITORY,
};
use co_github::{
    AskAgain,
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
    proofs::Proofs,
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
    /// The commit on main that brought it.
    rev: String,
    /// Its path.
    path: String,
    text: String,
}

impl Note {
    /// Those on what a company has to do, as git takes paths.
    fn asking() -> String {
        format!("{NOTES}*{NOTE_ASKS}")
    }

    /// By what its answer is kept: its commit and its path.
    pub(crate) fn key(&self) -> String {
        format!("{}:{}", self.rev, self.path)
    }
}

impl fmt::Display for Note {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.text.trim())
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

    /// Where the repository of `of` is fetched from.
    fn address(&self, of: &Commit) -> Result<String, Refusal> {
        let main = GitIn::of(self.checkout, self.env);
        let address = main.git(&["ls-remote", "--get-url", &of.url()])?;
        Ok(address.trim().to_owned())
    }

    /// The notes that came to main between `from` and `to`, those that a release took away again too.
    pub(crate) fn notes(&self, from: &Commit, to: &str) -> Result<Vec<Note>, Refusal> {
        let history = self.history(from)?;
        let there = GitIn::of(&history, self.env);
        let range = format!("{}..{to}", from.rev);
        // A note of a branch that came by a merge commit counts as that commit's.
        let log = [
            "log",
            "--first-parent",
            "--diff-merges=first-parent",
            "--no-renames",
            "--diff-filter=A",
            "--name-only",
            "-z",
            "--format=%x00%H",
        ];
        let told = there.git(&[&log[..], &[&range, "--", &Note::asking()]].concat())?;
        // Nothing stands before the name of each commit, and each file and the name end with a zero byte.
        let mut words = told.split('\0');
        let mut rev = "";
        let mut notes = Vec::new();
        while let Some(word) = words.next() {
            if word.is_empty() {
                rev = words.next().unwrap_or_default();
                continue;
            }
            let path = word.strip_prefix('\n').unwrap_or(word);
            notes.push(there.note(rev, path)?);
        }
        Ok(notes)
    }

    /// Main as it stands now, and the notes that the merge of `head` into it brings.
    fn brought(&self, head: &Commit) -> Result<(Sha, Vec<Note>), Refusal> {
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
        let added = there.git(&[
            "diff",
            "--no-renames",
            "--diff-filter=A",
            "--name-only",
            "-z",
            main.as_str(),
            &tree,
            "--",
            &Note::asking(),
        ])?;
        let added = added.split_terminator('\0');
        let notes = added.map(|path| there.note(&tree, path));
        Ok((main, notes.collect::<Result<_, _>>()?))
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
    /// The note at `path` in `rev`.
    fn note(&self, rev: &str, path: &str) -> Result<Note, Refusal> {
        Ok(Note {
            rev: rev.to_owned(),
            path: path.to_owned(),
            text: self.git(&["show", &format!("{rev}:{path}")])?,
        })
    }
}

/// The question of `co pr merge` about the notes that a merge into co's repository brings.
pub struct MergeNotes<'a> {
    kept: Kept<'a>,
    /// What was prepared, or who does what once the version serves; none where the call does not say.
    done: Option<&'a str>,
    /// How often main is fetched again that does not show the merge yet.
    again: AskAgain,
}

impl<'a> MergeNotes<'a> {
    /// The question of a call that says `done`, in the company whose main checkout is `checkout` and whose update works in
    /// `builds`.
    pub fn of(
        (checkout, env, builds): (&'a Path, &'a Env, &Path),
        done: Option<&'a str>,
        again: AskAgain,
    ) -> MergeNotes<'a> {
        MergeNotes {
            kept: Kept::of(checkout, env, builds),
            done,
            again,
        }
    }

    /// Keeps the answer to each note of `asked` by the commit that brought it to main after `asked` was read.
    fn keep(&self, request: &MergeRequest, asked: &Asked) -> Result<(), Refusal> {
        let from = Commit {
            repo: request.pr.repo.clone(),
            rev: asked.main.clone(),
        };
        let landed = || -> Result<Vec<Note>, Refusal> {
            let mut notes = self.kept.notes(&from, Commit::MAIN)?;
            notes.retain(|note| asked.files.contains(&note.path));
            Ok(notes)
        };
        let whole = |notes: &Result<Vec<Note>, Refusal>| {
            let shows = |notes: &Vec<Note>| notes.len() >= asked.files.len();
            notes.as_ref().is_ok_and(shows)
        };
        let mut notes = landed();
        if !whole(&notes) {
            self.again.until(|| {
                notes = landed();
                whole(&notes)
            });
        }
        if !whole(&notes) {
            notes?;
            return Err(Refusal::new("main does not show the merge yet"));
        }
        let lock = self.kept.locks_known()?;
        let mut known = self.kept.known()?;
        known.answers(notes?, &asked.done);
        self.kept.keep_known(&known)?;
        drop(lock);
        Ok(())
    }
}

impl Asks for MergeNotes<'_> {
    fn lets(&self, request: &MergeRequest) -> Result<Option<Asked>, Refusal> {
        let MergeRequest { pr, sha, .. } = request;
        let refused = |why: String| Refusal::new(format!("{pr} is not merged: {why}"));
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
        let asks = brought.filter(|(_, notes)| !notes.is_empty());
        match (asks, self.done) {
            (None, None) => Ok(None),
            (None, Some(_)) => Err(refused(
                "it asks nothing of the company, so leave out --done".to_owned(),
            )),
            (Some((main, notes)), Some(done)) => Ok(Some(Asked {
                main,
                files: notes.into_iter().map(|note| note.path).collect(),
                done: done.to_owned(),
            })),
            (Some((_, notes)), None) => {
                let notes: Vec<String> = notes.iter().map(Note::to_string).collect();
                Err(refused(format!(
                    "it asks something of the company:\n{}\nAdd --done \"<what you prepared, or who does what once the \
                     version serves>\" to the same call, for this one alone",
                    notes.join("\n")
                )))
            }
        }
    }

    fn keeps(&self, request: &MergeRequest, asked: &Asked) -> String {
        match self.keep(request, asked) {
            Ok(()) => {
                "the answer is kept: the version with this change doesn't ask for it"
                    .to_owned()
            }
            Err(why) => format!(
                "the answer is not kept, so the version with this change asks for it: {why}"
            ),
        }
    }
}
