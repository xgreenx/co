//! The numbers of `co`'s versions, for whoever takes it from its releases: once a day one is cut from the state of `main`
//! that serves here and passed its look. Its request brings the notes in `changes/` into the changelog. The paths are
//! those of `co`'s own repository, since it cuts the releases of this program alone.

use std::fs;

use co_core::{Build, IfThere as _, Refusal, Replace as _, ShortSha as _};
use co_github::Commit;
use co_watch::train::Opened;
use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use serde::{Deserialize, Serialize};

use super::BUILT;
use super::fetch::Version;
use super::live::Offer;
use super::main_git::MainGit;
use super::next::Tags;
use super::proofs::Proofs;
use super::version::{At as _, Halt, Stage, Stands, Trials, Way};

/// The last number that this machine cut, in the folder of the trials.
const LAST: &str = "number.json";
/// The checkout that a number is cut in, in the same folder.
const CHECKOUT: &str = "number";
/// How the branch of a number's request begins.
const BRANCH: &str = "version-";
/// The manifest that holds the number, and the lock file that repeats it.
const MANIFEST: &str = "crates/co-cli/Cargo.toml";
const LOCKED: &str = "Cargo.lock";
/// The changelog, the folder of its next part's notes, and what brings those in.
const LOG: &str = "CHANGELOG.md";
const NOTES: &str = "changes";
const CUT: &str = "changes/changes.py";
/// What a note ends with, and one on what a company has to do.
const NOTE: &str = ".md";
const ASKS: &str = ".do.md";

/// The files that the request of a number changes, `changes/` aside.
pub(crate) const NUMBERED: [&str; 3] = [LOG, LOCKED, MANIFEST];

/// The last number cut here.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Last {
    /// The day in UTC. It is kept before the number is cut, so that one that fails waits for the next day.
    day: Date,
    /// The branch of its request; none in a record of an earlier version, which kept the day alone.
    #[serde(default)]
    branch: Option<String>,
}

/// The manifest's part that holds the number.
#[derive(Deserialize)]
struct Manifest {
    package: Package,
}

#[derive(Deserialize)]
struct Package {
    version: Version,
}

/// A number to cut.
struct Number {
    day: Date,
    /// The state of `main` it is cut from.
    of: Commit,
    last: Version,
    next: Version,
}

impl Number {
    fn branch(&self) -> String {
        format!("{BRANCH}{}", self.next)
    }

    /// `release.yml` and `ci.yml` know the commit of a number by this beginning.
    fn title(&self) -> String {
        format!("chore: version {}", self.next)
    }

    fn body(&self) -> String {
        let Number { of, last, next, .. } = self;
        let short = of.rev.short_sha();
        format!(
            "Whoever takes `co` from its releases gets what `main` has got since {last}.\n\n\
             **Changes**\n\
             - `co` is {next}.\n\
             - `{LOG}` has the part `{next}`, written by `python3 -I {CUT} cut {next}` from `main` at {short}, which also \
             deletes the notes in `{NOTES}/`.\n\n\
             **What the merge starts:** `release.yml` tests and builds the merged commit and publishes it.\n\n\
             **Verified**\n\
             - `main` at {short} served a company and passed its look there.\n\n\
             **Not verified**\n\
             - What `main` got after {short}. The release holds that too, and its notes stay in `{NOTES}/` for the next \
             number.\n"
        )
    }

    /// `text` with the number moved: `before`, which stands in it once, holds the old one.
    fn moved(&self, file: &str, text: &str, before: &str) -> Result<String, Refusal> {
        let line = |version: &Version| format!("{before}version = \"{version}\"\n");
        let old = line(&self.last);
        match text.matches(&old).count() {
            1 => Ok(text.replace(&old, &line(&self.next))),
            count => Err(Refusal::new(format!("{file} holds {old:?} {count} times, not once"))),
        }
    }
}

impl Way<'_> {
    /// Opens the request of the day's number, where the settings ask for numbers and one is due. That of a call that ended
    /// before it told of it comes first.
    pub(crate) fn number(&self, stands: &Stands) -> Result<Option<Opened>, Halt> {
        if let Some(opened) = self.untold(stands).at(Stage::Checks)? {
            return Ok(Some(opened));
        }
        match self.due(stands).at(Stage::Checks)? {
            Some(number) => self.cut(&number).at(Stage::Number).map(Some),
            None => Ok(None),
        }
    }

    /// The open request of the last number while it is a draft, as it was opened: the daemon makes it ready once it hears of
    /// it.
    fn untold(&self, stands: &Stands) -> Result<Option<Opened>, Refusal> {
        let Some(branch) = self.proofs().last_number()?.and_then(|last| last.branch) else {
            return Ok(None);
        };
        let github = self.update.github;
        let open = github.open_pr(&stands.named.repo, &branch).map_err(Refusal::of)?;
        let Some(open) = open else {
            return Ok(None);
        };
        let request = github.pull_request(Some(&open.to_string()), None, &self.update.checkout);
        let request = request.map_err(Refusal::of)?;
        Ok(request.draft.then(|| Opened {
            pr: open,
            head: request.head_sha,
            passed: Vec::new(),
            laid: Vec::new(),
        }))
    }

    /// The number that is due: none on a day that has one, while the last one is on its way, and where `main` got nothing
    /// to tell of since.
    fn due(&self, Stands { named, serves, .. }: &Stands) -> Result<Option<Number>, Refusal> {
        let settings = Trials::of(&Build::at(self.update.checkout.join(BUILT)))?;
        if !settings.next.is_some_and(|next| next.numbers) || !serves || !self.passed(named)? {
            return Ok(None);
        }
        let day = |at: Timestamp| at.to_zoned(TimeZone::UTC).date();
        let today = day(self.clock.now());
        if self.proofs().last_number()?.is_some_and(|last| last.day == today) {
            return Ok(None);
        }
        let history = self.history(named)?;
        let there = MainGit {
            main: &history,
            env: self.update.env,
        };
        let number = |rev: &str| -> Result<Version, Refusal> {
            let manifest = there.git(&["show", &format!("{rev}:{MANIFEST}")])?;
            let manifest: Manifest =
                toml::from_str(&manifest).map_err(|e| Refusal::new(format!("{MANIFEST} at {rev}: {e}")))?;
            Ok(manifest.package.version)
        };
        let last = number(named.rev.as_str())?;
        // A number that main has got since, and that does not serve yet.
        if number("main")? != last {
            return Ok(None);
        }
        let tags = Tags::of(&self.main().git(&["ls-remote", "--tags", &named.url()])?);
        let Some(released) = tags.commit(&last) else {
            return Ok(None);
        };
        let at = there.git(&["show", "--no-patch", "--format=%cI", released.as_str()])?;
        let at: Timestamp = at
            .trim()
            .parse()
            .map_err(|e| Refusal::new(format!("the time of {released}: {e}")))?;
        if day(at) == today {
            return Ok(None);
        }
        let notes = there.git(&["ls-tree", "--name-only", named.rev.as_str(), &format!("{NOTES}/")])?;
        if !notes.lines().any(|note| note.ends_with(NOTE)) {
            return Ok(None);
        }
        let asks = notes.lines().any(|note| note.ends_with(ASKS));
        let next = last
            .next(asks)
            .ok_or_else(|| Refusal::new(format!("{MANIFEST} holds {last}, which no number follows")))?;
        let number = Number {
            day: today,
            of: named.clone(),
            last,
            next,
        };
        let open = self.update.github.open_pr(&named.repo, &number.branch());
        Ok(open.map_err(Refusal::of)?.is_none().then_some(number))
    }

    /// Cuts `number` in a checkout of its own and opens its request.
    fn cut(&self, number: &Number) -> Result<Opened, Refusal> {
        self.proofs().keep_number(&Last {
            day: number.day,
            branch: Some(number.branch()),
        })?;
        let checkout = self.folder().join(CHECKOUT);
        self.leave(&checkout)?;
        let (history, shown) = (self.history(&number.of)?, checkout.display().to_string());
        let from = history.display().to_string();
        self.main()
            .git(&["clone", "--quiet", "--shared", "--no-checkout", &from, &shown])?;
        let there = MainGit {
            main: &checkout,
            env: self.update.env,
        };
        there.git(&["checkout", "--quiet", "--detach", number.of.rev.as_str()])?;
        let cut = ["python3", "-I", CUT, "cut", &number.next.to_string()].map(str::to_owned);
        self.ran(&cut, &checkout, &[])?;
        for (file, before) in [(MANIFEST, "\n"), (LOCKED, "\nname = \"co-cli\"\n")] {
            let path = checkout.join(file);
            let failed = |e| Refusal::new(format!("{}: {e}", path.display()));
            let text = fs::read_to_string(&path).map_err(failed)?;
            fs::write(&path, number.moved(file, &text, before)?).map_err(failed)?;
        }
        there.git(&[&["add", "--"], &NUMBERED[..], &[NOTES]].concat())?;
        there.git(&["commit", "--quiet", "--signoff", "-m", &number.title()])?;
        let head = there.commit("HEAD")?;
        let branch = number.branch();
        let to = format!("+{head}:refs/heads/{branch}");
        there.git(&["push", "--quiet", &self.source(&number.of)?, &to])?;
        let request = self.requests.open(&Offer {
            repo: &number.of.repo,
            branch: &branch,
            title: &number.title(),
            body: &number.body(),
        })?;
        self.leave(&checkout)?;
        Ok(Opened {
            pr: request,
            head,
            passed: Vec::new(),
            laid: Vec::new(),
        })
    }
}

impl Proofs<'_> {
    fn last_number(&self) -> Result<Option<Last>, Refusal> {
        let file = self.folder.join(LAST);
        let unread = |why: String| Refusal::new(format!("{}: {why}", file.display()));
        let text = fs::read(&file).if_there().map_err(|e| unread(e.to_string()))?;
        text.map(|text| serde_json::from_slice(&text).map_err(|e| unread(e.to_string())))
            .transpose()
    }

    fn keep_number(&self, last: &Last) -> Result<(), Refusal> {
        let file = self.folder.join(LAST);
        let unwritten = |why: String| Refusal::new(format!("{}: {why}", file.display()));
        let text = serde_json::to_vec(last).map_err(|e| unwritten(e.to_string()))?;
        file.replace_with(&text).map_err(|e| unwritten(e.to_string()))
    }
}
