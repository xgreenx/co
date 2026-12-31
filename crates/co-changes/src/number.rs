//! The next number of `co`: when one is due, and the request that changes it, whose merge has `release.yml` publish the
//! version.
//!
//! A number is due where the newest commit of `main` that served and passed its look has a note. It begins at the tip of
//! `main` and tells every note there, since the release is built from the merged commit; the request says which commit
//! served. A note that ends with `.do.md` grows the middle number, any other the last one.

use std::env;

use serde::Deserialize;
use tempfile::tempdir;
use thiserror::Error;

use crate::{
    checkout::{
        Checkout,
        LOG,
        Refused,
    },
    notes::Section,
};

const MANIFEST: &str = "crates/co-cli/Cargo.toml";
const LOCKED: &str = "Cargo.lock";
/// How the branch of a number begins.
const BRANCH: &str = "version-";
/// How the line of a number's commit begins that names the newest state that had served.
const SERVED: &str = "Served: ";
/// The ref of `origin` that names the newest commit of `main` that served, wherever its program was built.
const SERVES: &str = "refs/served/main";

/// Why no number is due.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum NotDue {
    /// The request of a number is open. The next number changes with the notes, and two requests would change the same
    /// lines.
    #[error("{0} is open")]
    Open(String),
    /// `origin` names no state that served.
    #[error("no state of main has served")]
    NothingServed,
    /// `main` holds a newer number than what served.
    #[error("{0} is on its way: no state of main that holds it has served")]
    OnItsWay(String),
    /// The number that served has no tag.
    #[error("{0} is not published yet")]
    Unpublished(String),
    /// What served brings nothing to tell.
    #[error("main at {} has no note", short(.0))]
    NoNote(String),
    /// What served had a note, and `main` has none now.
    #[error("main has no note left")]
    NoneLeft,
}

/// Why no number came of a call.
#[derive(Debug, Error)]
pub enum Uncut {
    /// None is due.
    #[error(transparent)]
    NotDue(#[from] NotDue),
    /// Something failed.
    #[error(transparent)]
    Refused(#[from] Refused),
}

/// A number to cut from `main`.
#[derive(Clone, Debug)]
pub struct Number {
    /// The number before it.
    last: String,
    /// The number itself.
    pub next: String,
    /// The commit of `main` that it is cut from.
    pub commit: String,
    /// The newest state of `main` that served.
    served: String,
}

/// An open request, as `gh pr list` tells it.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Request {
    url: String,
    head_ref_name: String,
    is_cross_repository: bool,
}

#[derive(Deserialize)]
struct Manifest {
    package: Package,
}

#[derive(Deserialize)]
struct Package {
    version: String,
}

impl Number {
    fn branch(&self) -> String {
        format!("{BRANCH}{}", self.next)
    }

    /// `release.yml` and `ci.yml` know the commit of a number by this beginning.
    fn title(&self) -> String {
        format!("chore: version {}", self.next)
    }

    /// The line of its commit that names the state that served, for a later call.
    fn source(&self) -> String {
        format!("{SERVED}{}", self.served)
    }

    fn body(&self) -> String {
        format!(
            "\
Whoever takes `co` from its releases gets what `main` has got since {last}.

**Changes**
- `co` is {next}.
- `{LOG}` has the part `{next}`, written by `co-changes cut {next}` from `main` at {commit}, which also deletes the \
notes in `changes/`.

**What the merge starts:** `release.yml` tests and builds the merged commit and publishes it.

**Verified**
- `main` at {served} served and passed its look.

**Not verified**
- What `main` got after {served}. The release holds that too, and `{LOG}` tells it up to {commit}. Before the merge, \
`git diff --name-status {commit} origin/main -- 'changes/*.md'` may print only new notes, and no `.do.md`. Anything \
else: close this and cut the number again, or `{LOG}` lacks a step to take, or tells what `main` has changed or \
dropped since.
",
            last = self.last,
            next = self.next,
            commit = short(&self.commit),
            served = short(&self.served),
        )
    }

    /// `text` with the number moved: `before`, which stands in it once, holds the old one.
    fn moved(&self, text: &str, before: &str) -> Result<String, Refused> {
        let line = format!("{before}version = \"{}\"\n", self.last);
        match text.matches(&line).count() {
            1 => Ok(
                text.replace(&line, &format!("{before}version = \"{}\"\n", self.next))
            ),
            times => Err(Refused::Places { line, times }),
        }
    }
}

impl Checkout {
    /// The number that is due.
    pub fn due(&self) -> Result<Number, Uncut> {
        let fields = "url,headRefName,isCrossRepository";
        let asked = ["pr", "list", "--limit", "1000", "--json", fields];
        let open: Vec<Request> =
            serde_json::from_str(&self.ran("gh", &asked)?).map_err(Refused::from)?;
        let ours = |request: &Request| {
            request.head_ref_name.starts_with(BRANCH) && !request.is_cross_repository
        };
        if let Some(request) = open.into_iter().find(ours) {
            return Err(NotDue::Open(request.url).into());
        }
        let fetch = ["fetch", "--quiet", "--tags", "--force", "origin", "main"];
        self.ran("git", &fetch)?;
        let main = self.commit("FETCH_HEAD")?;
        let served = self.served()?;
        self.ran("git", &["merge-base", "--is-ancestor", &served, &main])?;
        let last = self.number_at(&served)?;
        let newest = self.number_at(&main)?;
        if newest != last {
            return Err(NotDue::OnItsWay(newest).into());
        }
        if self
            .ran("git", &["tag", "--list", &last])?
            .trim()
            .is_empty()
        {
            return Err(NotDue::Unpublished(last).into());
        }
        if self.notes_at(&served)?.is_empty() {
            return Err(NotDue::NoNote(served).into());
        }
        let told = self.notes_at(&main)?;
        if told.is_empty() {
            return Err(NotDue::NoneLeft.into());
        }
        let Some([first, middle, end]) = places(&last) else {
            return Err(Refused::NoVersion(last).into());
        };
        let next = if told.contains(&Section::Do) {
            format!("{first}.{}.0", middle + 1)
        } else {
            format!("{first}.{middle}.{}", end + 1)
        };
        Ok(Number {
            last,
            next,
            commit: main,
            served,
        })
    }

    /// Cuts the number that is due, opens its draft and answers the draft's link.
    pub fn open_number(&self) -> Result<String, Uncut> {
        let number = self.pushed(self.due()?)?;
        let (branch, title, body) = (number.branch(), number.title(), number.body());
        let mut asked = vec!["pr", "create", "--draft", "--base", "main"];
        asked.extend(["--head", &branch, "--title", &title, "--body", &body]);
        Ok(self.ran("gh", &asked)?.trim().to_owned())
    }

    /// Cuts `number` and pushes its branch. One that is there already, whose request was refused, stays as it is.
    fn pushed(&self, number: Number) -> Result<Number, Refused> {
        let branch = format!("refs/heads/{}", number.branch());
        if !self
            .ran("git", &["ls-remote", "origin", &branch])?
            .is_empty()
        {
            self.ran("git", &["fetch", "--quiet", "origin", &branch])?;
            let said = self.ran("git", &["log", "-1", "--format=%B", "FETCH_HEAD"])?;
            let mut states = said.lines().filter_map(|line| line.strip_prefix(SERVED));
            let (Some(served), None) = (states.next(), states.next()) else {
                return Err(Refused::NoState(number.branch()));
            };
            return Ok(Number {
                commit: self.commit("FETCH_HEAD^")?,
                served: served.to_owned(),
                ..number
            });
        }
        let folder = tempdir().map_err(|source| Refused::File {
            path: env::temp_dir(),
            source,
        })?;
        let at = folder.path().join("co");
        let shown = at.to_string_lossy();
        let add = [
            "worktree",
            "add",
            "--quiet",
            "--detach",
            &shown,
            &number.commit,
        ];
        self.ran("git", &add)?;
        let beside = Self::at(&at);
        let done = beside.commit_number(&number).and_then(|()| {
            let push = ["push", "--quiet", "origin", &format!("HEAD:{branch}")];
            beside.ran("git", &push)
        });
        let removed = self.ran("git", &["worktree", "remove", "--force", &shown]);
        done.and(removed)?;
        Ok(number)
    }

    /// Commits `number` in this checkout.
    fn commit_number(&self, number: &Number) -> Result<(), Refused> {
        self.cut(&number.next)?;
        for (file, before) in [(MANIFEST, "\n"), (LOCKED, "\nname = \"co-cli\"\n")] {
            self.write(file, &number.moved(&self.read(file)?, before)?)?;
        }
        self.ran("git", &["add", "--", LOG, LOCKED, MANIFEST, "changes"])?;
        let (title, source) = (number.title(), number.source());
        let commit = [
            "commit",
            "--quiet",
            "--signoff",
            "-m",
            &title,
            "-m",
            &source,
        ];
        self.ran("git", &commit)?;
        Ok(())
    }

    /// The commit of the newest state of `main` that served.
    fn served(&self) -> Result<String, Uncut> {
        let named = self.ran("git", &["ls-remote", "origin", SERVES])?;
        let commit = named.split_whitespace().next();
        Ok(commit.ok_or(NotDue::NothingServed)?.to_owned())
    }

    fn commit(&self, rev: &str) -> Result<String, Refused> {
        Ok(self.ran("git", &["rev-parse", rev])?.trim().to_owned())
    }

    /// The number that `rev` holds.
    fn number_at(&self, rev: &str) -> Result<String, Refused> {
        let text = self.ran("git", &["show", &format!("{rev}:{MANIFEST}")])?;
        toml::from_str(&text)
            .map(|manifest: Manifest| manifest.package.version)
            .map_err(|source| Refused::Manifest {
                file: MANIFEST,
                rev: rev.to_owned(),
                source: Box::new(source),
            })
    }

    /// The section of each note that `rev` holds.
    fn notes_at(&self, rev: &str) -> Result<Vec<Section>, Refused> {
        let names = self.ran("git", &["ls-tree", "--name-only", rev, "changes/"])?;
        let files = names
            .lines()
            .filter_map(|name| name.strip_prefix("changes/"));
        Ok(files.filter_map(Section::of).collect())
    }
}

/// The three places of the number `version`; none for a word of another shape.
pub(crate) fn places(version: &str) -> Option<[u64; 3]> {
    let digits = |place: &str| place.bytes().all(|b| b.is_ascii_digit());
    let places = version.split('.').map(|place| {
        let place = Some(place).filter(|place| digits(place))?;
        place.parse().ok()
    });
    places.collect::<Option<Vec<_>>>()?.try_into().ok()
}

/// The first eight digits of `commit`.
pub fn short(commit: &str) -> &str {
    commit.get(..8).unwrap_or(commit)
}
