//! `co version next`: which version comes next, and what keeps it from coming by itself. An open request goes first, so
//! that a newer version never starts the way anew; then a look that has not passed; then the newest version that is out.
//! It waits for an answer where a version failed its trial, where the company went back from one or closed its request,
//! and where a note says that a company has something to do.

use std::{
    collections::BTreeMap,
    fmt,
    fs,
    io::Write,
    path::{
        Path,
        PathBuf,
    },
    slice,
};

use co_core::{
    IfThere as _,
    PrState,
    PullRequestRef,
    Refusal,
    ReleaseRef,
    Replace as _,
    Sha,
};
use co_github::{
    Answers,
    Commit,
};
use co_watch::train::{
    End,
    LastCall,
};
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};

use super::{
    fetch::Version,
    proofs::Proofs,
    version::{
        At as _,
        BRANCH,
        Halt,
        Next,
        REQUEST,
        Stage,
        Stands,
        To,
        VersionArgs,
        Way,
    },
};
use crate::{
    cmd::msg::Print as _,
    git_in::GitIn,
};

/// What stopped the way so far and what was done about it, in the folder of the trials.
const KNOWN: &str = "known.json";
/// How far the daemon's last call came, in the same folder.
const LAST_CALL: &str = "next.json";
/// The history of co's repository, in the same folder.
const HISTORY: &str = "history.git";
/// The notes on what a company has to do.
const NOTES: &str = "changes/*.do.md";

/// What the way of the versions has met, each with what was done about it.
#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Known {
    /// The versions that no way goes to again, by their commits.
    left: BTreeMap<Sha, Left>,
    /// What was done about each note, by its commit and its path.
    notes: BTreeMap<String, String>,
}

/// Why a version is passed over.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Left {
    why: String,
    /// What was done about it; until then nothing newer comes.
    done: Option<String>,
}

/// A note on what a company has to do.
struct Note {
    /// The commit that brought it, and its path.
    from: String,
    text: String,
}

impl fmt::Display for Note {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.text.trim())
    }
}

/// What a call says about what stopped the way.
struct Answer<'a> {
    /// What was done about it; taken by the first stop that it answers.
    done: Option<&'a str>,
    /// Whether the call tries anew what was left.
    again: bool,
}

/// A version that is out.
struct Out {
    commit: Commit,
    version: Version,
}

impl Way<'_> {
    /// Goes on with what comes next.
    pub(crate) fn next(
        &self,
        args: &VersionArgs,
        out: &mut dyn Write,
    ) -> Result<End, Halt> {
        let stands = self.stands()?;
        if let Some(to) = self.under_way(&stands).at(Stage::Checks)? {
            if args.done.is_some() || args.again {
                return Err("nothing waits for --done or --again").at(Stage::Checks);
            }
            return self.to(to, &stands, args, out);
        }
        let mut known = self.known().at(Stage::Checks)?;
        self.leaves(&stands, &mut known).at(Stage::Checks)?;
        let mut answer = Answer {
            done: args.done.as_deref(),
            again: args.again,
        };
        if args.again {
            self.tries_again(&mut known).at(Stage::Checks)?;
        } else {
            self.goes_past_left(&mut known, &mut answer)
                .at(Stage::Answer)?;
        }
        let next = self.newest(&stands.named, &mut known).at(Stage::Checks)?;
        if let Some(next) = &next {
            self.goes_past_notes(&stands.named, next, &mut known, &mut answer)
                .at(Stage::Answer)?;
        }
        if answer.done.is_some() {
            return Err("nothing waits for --done").at(Stage::Checks);
        }
        let Some(next) = next else {
            let named = &stands.named;
            out.print(format_args!("nothing newer than {named} is out\n"))?;
            return Ok(End::Newest);
        };
        let went = self.to(To::Version(next.version), &stands, args, out);
        went.map_err(|halt| match halt.stage {
            Some(Stage::Trial) => {
                known.leave(&next.commit.rev, halt.why.to_string());
                match self.keep_known(&known) {
                    Ok(()) => Halt {
                        why: Refusal::new(format!("{}\n{WAITS}", halt.why)),
                        ..halt
                    },
                    Err(unkept) => Halt {
                        why: Refusal::new(format!("{}\n{unkept}", halt.why)),
                        ..halt
                    },
                }
            }
            _ => halt,
        })
    }

    fn to(
        &self,
        to: To,
        stands: &Stands,
        args: &VersionArgs,
        out: &mut dyn Write,
    ) -> Result<End, Halt> {
        out.print(format_args!("next: `co version {to}`\n"))?;
        let args = VersionArgs {
            to,
            seen: args.seen.clone(),
            done: None,
            again: false,
            row: args.row.clone(),
            by_itself: args.by_itself,
        };
        self.on(stands, &args, out)
    }

    /// Goes on with what comes next and writes how far it came, for the daemon that called it. While another call is
    /// under way that one writes.
    pub fn reports(
        &self,
        args: &VersionArgs,
        out: &mut dyn Write,
    ) -> Result<(), Refusal> {
        let end = match self.goes(args, out) {
            Ok(None) => return Ok(()),
            Ok(Some(end)) => end,
            Err(halt) if halt.stage.is_none_or(Stage::may_pass) => {
                End::Missed(halt.why.to_string())
            }
            Err(halt) => End::Stopped(halt.why.to_string()),
        };
        if let End::Stopped(why) | End::Missed(why) = &end {
            out.print(format_args!("{why}\n"))?;
        }
        self.ended(end)
    }

    /// Writes for the daemon how far a call came.
    pub(crate) fn ended(&self, end: End) -> Result<(), Refusal> {
        let file = Way::last_call(&self.update.builds);
        let last = LastCall {
            at: Timestamp::now(),
            end,
        };
        last.keep(&file)
            .map_err(|e| Refusal::new(format!("{}: {e}", file.display())))
    }

    /// Where a call writes how far it came, in the update's folder `builds`.
    pub(crate) fn last_call(builds: &Path) -> PathBuf {
        Proofs::folder_in(builds).join(LAST_CALL)
    }

    /// What is begun and not over: an open request, or the version that main names while it has not passed its look.
    fn under_way(&self, stands: &Stands) -> Result<Option<To>, Refusal> {
        let main = self.main();
        let ours = main.repository()?;
        let pushed = main.git(&[
            "ls-remote",
            &main.address()?,
            &format!("refs/heads/{BRANCH}*"),
        ])?;
        for line in pushed.lines() {
            let branch = line.rsplit("refs/heads/").next().unwrap_or(line);
            // Another branch may begin alike.
            let Some(to) = To::of_branch(branch) else {
                continue
            };
            let open = self.update.github.open_pr(&ours, branch);
            if open.map_err(Refusal::of)?.is_some() {
                return Ok(Some(to));
            }
        }
        if stands.serves && self.passed(&stands.named)? {
            return Ok(None);
        }
        // A way back, called again once main is back, looks at what serves.
        if self.went_back(&stands.named)? {
            return Ok(Some(To::Back));
        }
        Ok(self.pinned(&stands.head)?.map(To::Version))
    }

    /// Leaves the version that the company went back from, and forgets those that the serving one holds.
    fn leaves(&self, stands: &Stands, known: &mut Known) -> Result<(), Refusal> {
        if self.went_back(&stands.named)? {
            let left = Next::of(&To::Back, &self.main(), (&stands.head, &stands.named))?;
            known.leave(&left.commit.rev, "the company went back from it".to_owned());
        }
        self.drop_older(&stands.named, known)
    }

    /// Refused while a version that was left has no answer.
    fn goes_past_left(
        &self,
        known: &mut Known,
        answer: &mut Answer<'_>,
    ) -> Result<(), Refusal> {
        let open = known
            .left
            .iter_mut()
            .filter(|(_, left)| left.done.is_none());
        let open: Vec<_> = open.collect();
        if open.is_empty() {
            return Ok(());
        }
        let Some(what) = answer.done.take() else {
            let open: Vec<String> = open
                .iter()
                .map(|(rev, left)| format!("{rev}: {}", left.why))
                .collect();
            return Err(Refusal::new(format!("{}\n{WAITS}", open.join("\n"))));
        };
        for (_, left) in open {
            left.done = Some(what.to_owned());
        }
        self.keep_known(known)
    }

    /// Forgets that a version was left which waits for an answer, so it is tried again. Refused where none does.
    fn tries_again(&self, known: &mut Known) -> Result<(), Refusal> {
        let before = known.left.len();
        known.left.retain(|_, left| left.done.is_some());
        if known.left.len() == before {
            return Err(Refusal::new("nothing waits for --again"));
        }
        self.keep_known(known)
    }

    /// Forgets each version that waits for an answer and that `named`, which serves, holds already: somebody brought one at
    /// least as new by its number.
    fn drop_older(&self, named: &Commit, known: &mut Known) -> Result<(), Refusal> {
        let open = known.left.iter().filter(|(_, left)| left.done.is_none());
        let open: Vec<Sha> = open.map(|(rev, _)| rev.clone()).collect();
        if open.is_empty() {
            return Ok(());
        }
        let history = self.history(named)?;
        let there = GitIn::of(&history, self.update.env);
        for rev in open {
            let more = there.git(&[
                "rev-list",
                "--count",
                rev.as_str(),
                &format!("^{}", named.rev),
            ])?;
            if more.trim() == "0" {
                known.left.remove(&rev);
            }
        }
        self.keep_known(known)
    }

    /// Refused while a note between `named` and `next` has no answer.
    fn goes_past_notes(
        &self,
        named: &Commit,
        next: &Out,
        known: &mut Known,
        answer: &mut Answer<'_>,
    ) -> Result<(), Refusal> {
        let mut open = self.notes(named, &next.commit)?;
        open.retain(|note| !known.notes.contains_key(&note.from));
        if open.is_empty() {
            return Ok(());
        }
        let Some(what) = answer.done.take() else {
            let open: Vec<String> = open.iter().map(Note::to_string).collect();
            // An answer without `--again` would pass over the version that this call tries anew.
            let words = if answer.again {
                "--again --done"
            } else {
                "--done"
            };
            return Err(Refusal::new(format!(
                "{} asks something of the company:\n{}\n`co version next {words} \"<what you did>\"` goes on",
                next.version,
                open.join("\n")
            )));
        };
        for note in open {
            known.notes.insert(note.from, what.to_owned());
        }
        self.keep_known(known)
    }

    /// The newest version after `named` that is out; none where a version that was left is newer than all others. One
    /// whose request was closed is left from then on.
    fn newest(&self, named: &Commit, known: &mut Known) -> Result<Option<Out>, Refusal> {
        let main = self.main();
        let url = named.url();
        let tip = main.tip(&url, "main")?;
        let tip =
            tip.ok_or_else(|| Refusal::new(format!("{} has no main", named.repo)))?;
        let tags = Tags::of(&main.git(&["ls-remote", "--tags", &url])?);
        let merged = self
            .update
            .github
            .merged(&named.repo, &tip, Some(&named.rev));
        for landed in merged.map_err(Refusal::of)? {
            if known.left.contains_key(&landed.commit) {
                return Ok(None);
            }
            let Some(version) = tags.version(&landed.commit) else {
                continue;
            };
            let release = ReleaseRef {
                repo: named.repo.clone(),
                tag: version.to_string(),
            };
            if !self
                .update
                .github
                .published(&release)
                .map_err(Refusal::of)?
            {
                continue;
            }
            let commit = Commit {
                repo: named.repo.clone(),
                rev: landed.commit.clone(),
            };
            if let Some(why) = self.closed(&commit, &version)? {
                known.leave(&landed.commit, why);
                self.keep_known(known)?;
                return Err(Refusal::new(format!(
                    "{} {WAITS}",
                    known.left[&landed.commit].why
                )));
            }
            return Ok(Some(Out { commit, version }));
        }
        Ok(None)
    }

    /// That somebody closed the request that this machine opened for `version`, made of `commit`. Refused where GitHub does
    /// not tell.
    fn closed(
        &self,
        commit: &Commit,
        version: &Version,
    ) -> Result<Option<String>, Refusal> {
        let Some(request) = self.proofs().kept::<PullRequestRef>(commit, REQUEST)? else {
            return Ok(None);
        };
        let states = self
            .update
            .github
            .pr_states(slice::from_ref(&request))
            .and_then(Answers::whole);
        match states.map_err(Refusal::of)?.get(&request) {
            Some(PrState::Closed) => Ok(Some(format!(
                "{request}, the request of {version}, was closed."
            ))),
            Some(PrState::Open | PrState::Merged) => Ok(None),
            None => Err(Refusal::new(format!(
                "GitHub does not tell what became of {request}"
            ))),
        }
    }

    /// The repository on this machine that holds the main branch of the one `of` is of, fetched now.
    pub(crate) fn history(&self, of: &Commit) -> Result<PathBuf, Refusal> {
        let history = self.folder().join(HISTORY);
        let main = self.main();
        let address = main.git(&["ls-remote", "--get-url", &of.url()])?;
        if !history.exists() {
            main.git(&["init", "--quiet", "--bare", &history.display().to_string()])?;
        }
        let there = GitIn::of(&history, self.update.env);
        there.git(&[
            "fetch",
            "--quiet",
            address.trim(),
            "+refs/heads/main:refs/heads/main",
        ])?;
        Ok(history)
    }

    /// The notes that came between `from` and `to`, those that a release took away again too.
    fn notes(&self, from: &Commit, to: &Commit) -> Result<Vec<Note>, Refusal> {
        let history = self.history(from)?;
        let there = GitIn::of(&history, self.update.env);
        let range = format!("{}..{}", from.rev, to.rev);
        let log = [
            "log",
            "--no-renames",
            "--diff-filter=A",
            "--name-only",
            "--format=%x00%H",
        ];
        let told = there.git(&[&log[..], &[&range, "--", NOTES]].concat())?;
        let mut notes = Vec::new();
        for commit in told.split('\0').skip(1) {
            let mut lines = commit.lines().filter(|line| !line.is_empty());
            let rev = lines.next().unwrap_or_default();
            for path in lines {
                let from = format!("{rev}:{path}");
                let text = there.git(&["show", &from])?;
                notes.push(Note { from, text });
            }
        }
        Ok(notes)
    }

    fn known(&self) -> Result<Known, Refusal> {
        let file = self.folder().join(KNOWN);
        let unread = |why: String| Refusal::new(format!("{}: {why}", file.display()));
        let text = fs::read(&file)
            .if_there()
            .map_err(|e| unread(e.to_string()))?;
        let known = text.map(|text| serde_json::from_slice(&text)).transpose();
        Ok(known
            .map_err(|e| unread(e.to_string()))?
            .unwrap_or_default())
    }

    fn keep_known(&self, known: &Known) -> Result<(), Refusal> {
        let file = self.folder().join(KNOWN);
        let unkept = |why: String| Refusal::new(format!("{}: {why}", file.display()));
        let text = serde_json::to_vec(known).map_err(|e| unkept(e.to_string()))?;
        file.replace_with(&text).map_err(|e| unkept(e.to_string()))
    }
}

/// How the way goes on past a version that was left.
const WAITS: &str = "nothing newer comes before `co version next --done \"<what you did>\"`, which passes it over, or \
                     `co version next --again`, which tries it anew";

impl Known {
    /// Leaves `version` for `why`, unless it was left before.
    fn leave(&mut self, version: &Sha, why: String) {
        let left = Left { why, done: None };
        self.left.entry(version.clone()).or_insert(left);
    }
}

/// The versions that the tags of co's repository name, by their commits.
struct Tags(BTreeMap<Sha, Vec<Version>>);

impl Tags {
    /// Those that `git ls-remote --tags` told.
    fn of(told: &str) -> Tags {
        let mut commits = BTreeMap::new();
        for line in told.lines() {
            let Some((rev, name)) = line.split_once("\trefs/tags/") else {
                continue;
            };
            // The commit of a tag that is an object of its own stands on the line after it.
            let name = name.strip_suffix("^{}").unwrap_or(name);
            if let (Ok(rev), Ok(version)) = (rev.parse::<Sha>(), name.parse::<Version>())
            {
                commits.insert(version.to_string(), (rev, version));
            }
        }
        let mut tags: BTreeMap<Sha, Vec<Version>> = BTreeMap::new();
        for (rev, version) in commits.into_values() {
            tags.entry(rev).or_default().push(version);
        }
        Tags(tags)
    }

    /// The version of `commit`, by its number where it has one: a number sorts before the name of a state of main.
    fn version(&self, commit: &Sha) -> Option<Version> {
        self.0.get(commit)?.first().cloned()
    }
}
