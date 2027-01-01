//! `co version next`: which version comes next, and what keeps it from coming by itself. A look that has
//! not passed goes first; then an open request, so that a newer version never starts the way anew; then the newest version
//! that is out. While the look waits for the log, the version after it goes as far as its request.
//! It waits for an answer where a version failed its trial, where the company went back from one or closed its request,
//! and where a note says that a company has something to do.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    fs,
    io::Write,
    ops::Not,
    path::{
        Path,
        PathBuf,
    },
    slice,
    sync::mpsc,
};

use co_callers::Compiler;
use co_core::{
    IfThere as _,
    PrState,
    PullRequestRef,
    Refusal,
    ReleaseRef,
    Sha,
    company::ORIGIN_MAIN,
};
use co_github::{
    Answers,
    Commit,
    Standing,
};
use co_watch::{
    kernel::Kernel,
    train::{
        End,
        LastCall,
    },
    watcher::Input,
};
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};

use super::{
    fencetests,
    fetch::Version,
    notes::{
        Kept,
        Note,
    },
    own::{
        COMPILER,
        OnMain,
    },
    proofs::{
        Proofs,
        Versions,
    },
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

/// How far the daemon's last call came, in the folder of the trials.
pub(crate) const LAST_CALL: &str = "next.json";
/// What the daemon's last call said, in the same folder.
const LOG: &str = "next.log";
/// What a call of the daemon writes that finds another one under way, in the same folder.
const KNOCK: &str = "knock";
/// What the way of the versions has met, each with what was done about it.
#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Known {
    /// The versions that no way goes to again, by their commits.
    left: BTreeMap<Sha, Left>,
    /// What was done about each note, by [`Note::key`].
    notes: BTreeMap<String, String>,
}

/// Why a version is passed over.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Left {
    why: String,
    /// What was done about it; until then nothing newer comes.
    done: Option<String>,
    /// Whether it is tried anew, until that trial ends: the call that tries it may be a later one than the call that
    /// says so.
    #[serde(default, skip_serializing_if = "Not::not")]
    again: bool,
}

impl Left {
    /// Whether nobody said yet how the way goes on past it.
    fn waits(&self) -> bool {
        self.done.is_none() && !self.again
    }
}

/// What a call says about what stopped the way.
struct Answer<'a> {
    /// What was done about it; taken by the first stop that it answers.
    done: Option<&'a str>,
    /// Whether the call tries anew what was left.
    again: bool,
}

/// A version.
pub(crate) struct Out {
    pub(crate) commit: Commit,
    pub(crate) version: Version,
}

/// An open request of the way.
struct Open {
    /// Where it goes.
    to: To,
    head: Sha,
    pr: PullRequestRef,
}

/// What comes after the version that main names.
enum Comes {
    /// This one, whose program is there.
    Out(Out),
    /// This one, whose program this machine builds.
    Own(Out),
    /// This one, of which this machine has a failed build: its checks go on.
    Checks(Out),
    /// Nothing, since the program of this commit, the newest one, is the same.
    Same(Sha),
    /// Nothing.
    Nothing,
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
                return Err(NO_QUESTION).at(Stage::Checks);
            }
            return self.to(to, &stands, args, out);
        }
        self.newer(&stands, args, out)
    }

    /// Keeps an answer that [`Way::leaves_to_daemon`] beside the call that is under way, and has that one look again.
    pub(crate) fn answers_beside(
        &self,
        args: &VersionArgs,
        out: &mut dyn Write,
    ) -> Result<(), Halt> {
        let stands = self.stands()?;
        if self.begun(&stands).at(Stage::Checks)?.is_some() {
            return Err(NO_QUESTION).at(Stage::Checks);
        }
        self.newer(&stands, args, out)?;
        self.knocks().at(Stage::Checks)
    }

    /// Goes to the newest version that is out, unless something before it waits for an answer.
    fn newer(
        &self,
        stands: &Stands,
        args: &VersionArgs,
        out: &mut dyn Write,
    ) -> Result<End, Halt> {
        let lock = self.kept().locks_known().at(Stage::Checks)?;
        let mut known = self.kept().known().at(Stage::Checks)?;
        let checked = self.checked(&stands.named.repo);
        // First, for the other forgets a version that the serving one holds.
        self.leaves_faulty((&stands.named, &checked), &mut known)
            .at(Stage::Checks)?;
        self.leaves(stands, &mut known).at(Stage::Checks)?;
        if args.by_itself {
            self.ends_failed(&checked).at(Stage::Checks)?;
        }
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
        let comes = self
            .newest((&stands.named, &checked), &mut known)
            .at(Stage::Checks)?;
        // What a version asks for is done for one that has a program.
        if let Comes::Out(next) = &comes {
            self.goes_past_notes(&stands.named, next, &mut known, &mut answer)
                .at(Stage::Answer)?;
        }
        if answer.done.is_some() {
            return Err("nothing waits for --done").at(Stage::Checks);
        }
        let own = matches!(comes, Comes::Own(_));
        let next = match comes {
            Comes::Out(next) | Comes::Own(next) => next,
            Comes::Checks(next) => {
                let version = &next.version;
                out.print(format_args!("the checks of {version} go on\n"))?;
                return Ok(End::Newest);
            }
            Comes::Same(newest) => {
                out.print(format_args!(
                    "passed over {newest}: since {} only tests and workflows changed, so the program is the same. The next \
                     commit that changes more brings it along\n",
                    stands.named
                ))?;
                return Ok(End::Newest);
            }
            Comes::Nothing => {
                let named = &stands.named;
                out.print(format_args!("nothing newer than {named} is out\n"))?;
                return Ok(End::Newest);
            }
        };
        if self.leaves_to_daemon(args).at(Stage::Checks)? {
            out.print(format_args!(
                "the answer is kept, and the daemon goes on with `co version {}`: {} says how far it came\n",
                next.version,
                Way::log(&self.update.builds).display()
            ))?;
            return Ok(End::Answered);
        }
        if own && !args.by_itself {
            let version = &next.version;
            out.print(format_args!(
                "GitHub has no program of {version}: the daemon has this machine build it\n"
            ))?;
            return Ok(End::Answered);
        }
        drop(lock);
        if own {
            return self.has_built((&stands.named, &next), out);
        }
        let went = self.to(To::Version(next.version), stands, args, out);
        let lock = self.kept().locks_known()?;
        let mut known = self.kept().known()?;
        let tried = went.as_ref().map_or_else(
            |halt| halt.stage == Some(Stage::Trial),
            |end| *end != End::Newest,
        );
        if tried && known.tried() {
            self.kept().keep_known(&known)?;
        }
        let went = went.map_err(|halt| match halt.stage {
            Some(Stage::Trial) => {
                known.leave(&next.commit.rev, halt.why.to_string());
                match self.kept().keep_known(&known) {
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
        });
        drop(lock);
        went
    }

    /// The version that main names and the one that comes next, where this machine builds it.
    pub(crate) fn next_own(&self) -> Result<Option<(Commit, Out)>, Refusal> {
        let stands = self.stands()?;
        let lock = self.kept().locks_known()?;
        let checked = self.checked(&stands.named.repo);
        let comes = self.newest((&stands.named, &checked), &mut self.kept().known()?)?;
        drop(lock);
        Ok(match comes {
            Comes::Own(next) => Some((stands.named, next)),
            Comes::Out(_) | Comes::Checks(_) | Comes::Same(_) | Comes::Nothing => None,
        })
    }

    /// Leaves the version after `named` whose build failed, once its checks passed.
    fn leaves_faulty(
        &self,
        (named, checked): (&Commit, &OnMain<'_>),
        known: &mut Known,
    ) -> Result<(), Refusal> {
        let Some((rev, why)) = self.proven_faulty(named, checked)? else {
            return Ok(());
        };
        known.tried();
        known.leave(&rev, why);
        self.kept().keep_known(known)?;
        self.forgets_unproven()
    }

    /// Whether the daemon goes on after the answer that `args` give: a trial starts sandboxes, which the session of who
    /// answers may not. A call with a row of its own opens the request itself, for that row.
    pub(crate) fn leaves_to_daemon(&self, args: &VersionArgs) -> Result<bool, Refusal> {
        let answers = args.done.is_some() || args.again;
        Ok(answers && args.row.is_none() && self.by_daemon()?)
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
            builds: false,
            fence_tests: false,
        };
        self.on(stands, &args, out)
    }

    /// Goes on with what comes next and writes how far it came, for the daemon that called it. While another call is
    /// under way that one writes, and hears that something moved.
    pub fn reports(
        &self,
        args: &VersionArgs,
        out: &mut dyn Write,
    ) -> Result<(), Refusal> {
        let end = match self.goes(args, out) {
            Ok(None) => return self.knocks(),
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

    /// Where the daemon writes what its last call says, in the update's folder `builds`.
    pub(crate) fn log(builds: &Path) -> PathBuf {
        Proofs::folder_in(builds).join(LOG)
    }

    /// What is begun and not over: a way back; the version that main names while it has not passed its look, for the
    /// request after it merges no sooner; an open request.
    fn under_way(&self, stands: &Stands) -> Result<Option<To>, Refusal> {
        let open = self.begun(stands)?;
        if open == Some(To::Back)
            || stands.serves && self.proofs().looked(&stands.named)?
        {
            return Ok(open);
        }
        // A way back, called again once main is back, looks at what serves.
        if self.went_back(&stands.named)? {
            return Ok(Some(To::Back));
        }
        Ok(self.pinned(&stands.head)?.map(To::Version).or(open))
    }

    /// Where the open request goes; none once it is closed, for the checks of its version or as one that lies behind what main
    /// names. One from before the company went back holds the fault that it went back for: it waits as a new version does,
    /// until somebody said what was done about it.
    fn begun(&self, stands: &Stands) -> Result<Option<To>, Refusal> {
        let Some(open) = self.open(stands)? else {
            return Ok(None);
        };
        if self.closes_behind(stands, &open)? || self.closes_failed(stands, &open)? {
            return Ok(None);
        }
        let Open { to, head, .. } = open;
        if to == To::Back
            || !self.went_back(&stands.named)?
            || self.proofs().stands(&head)?
        {
            return Ok(Some(to));
        }
        let lock = self.kept().locks_known()?;
        let mut known = self.kept().known()?;
        self.leaves(stands, &mut known)?;
        drop(lock);
        let answered = !known.left.values().any(Left::waits);
        Ok(answered.then_some(to))
    }

    /// Closes the request `open` of a version that lies behind the one that main names, and says whether it did. The way then
    /// goes on by itself.
    fn closes_behind(&self, stands: &Stands, open: &Open) -> Result<bool, Refusal> {
        let Some(commit) = self.commit_of(stands, open)? else {
            return Ok(false);
        };
        let named = &stands.named;
        if !self.kept().is_behind(&commit, named)? {
            return Ok(false);
        }
        self.closes(
            open,
            &commit,
            &format!("Main names {named} by now, which is newer than {commit} and holds all of it."),
        )?;
        Ok(true)
    }

    /// The commit of the version that the request `open` names; none for a way back, or where this machine keeps no such
    /// version.
    fn commit_of(&self, stands: &Stands, open: &Open) -> Result<Option<Commit>, Refusal> {
        let To::Version(version) = &open.to else {
            return Ok(None);
        };
        let rev = self.proofs().versions().commit(version)?;
        Ok(rev.map(|rev| Commit {
            repo: stands.named.repo.clone(),
            rev,
        }))
    }

    /// Closes the request `open` of `commit`, saying `why` there.
    fn closes(&self, open: &Open, commit: &Commit, why: &str) -> Result<(), Refusal> {
        // First, for a request that is closed while its record stands counts as somebody's no.
        self.proofs().forget(commit, REQUEST)?;
        self.requests.close(&open.pr, why)
    }

    /// Closes the request `open` of a version that this machine built once its checks on main ended without passing, and says
    /// whether it did. The way then goes on by itself.
    fn closes_failed(&self, stands: &Stands, open: &Open) -> Result<bool, Refusal> {
        let Some(commit) = self.commit_of(stands, open)? else {
            return Ok(false);
        };
        if self.ours(&commit)?.is_none() {
            return Ok(false);
        }
        let ended = match self.standing(&commit, &self.checked(&commit.repo))? {
            Standing::Passed | Standing::UnderWay => return Ok(false),
            Standing::Failed => "failed",
            Standing::Dropped => "were dropped",
        };
        self.closes(
            open,
            &commit,
            &format!(
                "The checks of {commit} on `main` {ended}, so this version does not come. The next one gets a request of its own."
            ),
        )?;
        Ok(true)
    }

    /// The open request, a way back before another; none where none is open. That of the version which main names has merged, also
    /// where GitHub still shows it as open.
    fn open(&self, stands: &Stands) -> Result<Option<Open>, Refusal> {
        let main = self.main();
        let named = self.pinned(&stands.head)?.map(To::Version);
        let ours = main.repository()?;
        let pushed = main.git(&[
            "ls-remote",
            &main.address()?,
            &format!("refs/heads/{BRANCH}*"),
        ])?;
        let mut first: Option<Open> = None;
        for line in pushed.lines() {
            let Some((head, branch)) = line.split_once("\trefs/heads/") else {
                continue;
            };
            // Another branch may begin alike.
            let Some(to) = To::of_branch(branch) else {
                continue
            };
            if Some(&to) == named.as_ref() || first.is_some() && to != To::Back {
                continue;
            }
            let open = self.update.github.open_pr(&ours, branch);
            if let Some(pr) = open.map_err(Refusal::of)? {
                let head = head.parse().map_err(Refusal::of)?;
                let is_back = to == To::Back;
                first = Some(Open { to, head, pr });
                if is_back {
                    break;
                }
            }
        }
        Ok(first)
    }

    /// Waits until `until`, when the log of `watched`, which serves, is read. Where the daemon brings the versions, the one
    /// after it is tried meanwhile and its request opened, also where it comes out by then: each call of the daemon that
    /// finds this one under way knocks.
    pub(crate) fn waits(
        &self,
        watched: &Commit,
        until: Timestamp,
        out: &mut dyn Write,
    ) -> Result<(), Refusal> {
        let (inputs, heard) = mpsc::channel();
        let deaf = |why: &dyn fmt::Display| {
            Refusal::new(format!("nothing tells when the log is to be read: {why}"))
        };
        let kernel = Kernel::start(inputs).map_err(|e| deaf(&e))?;
        kernel.wake_at(Some(until)).map_err(|e| deaf(&e))?;
        let mut looks = self.by_daemon()?;
        if looks {
            self.knocks()?;
            // Before the first look, so that no knock during it goes unheard.
            kernel
                .follow(&self.folder().join(KNOCK))
                .map_err(|e| deaf(&e))?;
        }
        loop {
            if looks {
                match self.ahead(watched, out) {
                    Ok(End::Newest) => {}
                    Ok(_) => looks = false,
                    // The call after this look meets it again, and tells whom it has to.
                    Err(halt) => {
                        out.print(format_args!("the next version waits: {}\n", halt.why))?
                    }
                }
            }
            loop {
                match heard.recv().map_err(|e| deaf(&e))? {
                    Input::Due => return Ok(()),
                    Input::Stopped(what) => return Err(deaf(&what)),
                    _ if looks => break,
                    _ => {}
                }
            }
        }
    }

    /// Has a call that waits look again for a newer version.
    pub(crate) fn knocks(&self) -> Result<(), Refusal> {
        self.writes(KNOCK, &Timestamp::now())
    }

    /// Whether a call found another one under way since `began`.
    pub(crate) fn knocked_since(&self, began: Timestamp) -> Result<bool, Refusal> {
        let file = self.folder().join(KNOCK);
        let knock = fs::read_to_string(&file)
            .if_there()
            .map_err(|e| Refusal::new(format!("{}: {e}", file.display())))?;
        let at = knock.and_then(|at| at.parse::<Timestamp>().ok());
        Ok(at.is_some_and(|at| at >= began))
    }

    /// Goes on with the version after `watched` as far as its request, and tells the daemon of one that it opened.
    fn ahead(&self, watched: &Commit, out: &mut dyn Write) -> Result<End, Halt> {
        let stands = self.stands()?;
        if stands.named != *watched {
            return Ok(End::Waits);
        }
        let args = VersionArgs {
            to: To::Next,
            seen: None,
            done: None,
            again: false,
            row: None,
            // It merges nothing.
            by_itself: true,
            builds: false,
            fence_tests: false,
        };
        let end = match self.begun(&stands).at(Stage::Checks)? {
            // Nothing newer comes beside a way back.
            Some(To::Back) => End::Waits,
            Some(to) => self.to(to, &stands, &args, out)?,
            None => self.newer(&stands, &args, out)?,
        };
        if matches!(end, End::Opened(_)) {
            self.ended(end.clone())?;
        }
        Ok(end)
    }

    /// Leaves the version that the company went back from, and forgets those that the serving one holds.
    fn leaves(&self, stands: &Stands, known: &mut Known) -> Result<(), Refusal> {
        if self.went_back(&stands.named)? {
            let left = Next::of(
                &To::Back,
                &self.main(),
                self.proofs().versions(),
                (&stands.head, &stands.named),
            )?;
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
        let open = known.left.iter_mut().filter(|(_, left)| left.waits());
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
        self.kept().keep_known(known)
    }

    /// Has each version that was left without an answer tried again. Refused where there is none.
    fn tries_again(&self, known: &mut Known) -> Result<(), Refusal> {
        let mut open = known
            .left
            .values_mut()
            .filter(|left| left.done.is_none())
            .peekable();
        if open.peek().is_none() {
            return Err(Refusal::new("nothing waits for --again"));
        }
        open.for_each(|left| left.again = true);
        self.kept().keep_known(known)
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
        self.kept().keep_known(known)
    }

    /// Refused while a note between `named` and `next` has no answer.
    fn goes_past_notes(
        &self,
        named: &Commit,
        next: &Out,
        known: &mut Known,
        answer: &mut Answer<'_>,
    ) -> Result<(), Refusal> {
        let mut open = self.kept().notes(named, next.commit.rev.as_str())?;
        open.retain(|note| !known.notes.contains_key(&note.key()));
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
        known.answers(open.iter().map(Note::key), what);
        self.kept().keep_known(known)
    }

    /// Each note between `named` and `next` that was answered, with its answer.
    pub(crate) fn answered(
        &self,
        named: &Commit,
        next: &Commit,
    ) -> Result<String, Refusal> {
        let known = self.kept().known()?;
        let notes = self.kept().notes(named, next.rev.as_str())?;
        let answered = notes.iter().filter_map(|note| {
            let done = known.notes.get(&note.key())?;
            Some(format!("{note}\n  - Answer: {done}\n"))
        });
        Ok(answered.collect())
    }

    /// The newest commit on the main of the repository of `of`; none where it has no main.
    pub(crate) fn tip(&self, of: &Commit) -> Result<Option<Sha>, Refusal> {
        self.main().tip(&of.url(), Commit::MAIN)
    }

    /// The newest version after `named` that is out or that this machine built, else what it builds itself; nothing where a
    /// version that was left is newer than all others. One that this machine built comes while its checks go on, and never
    /// once they failed. While those of one go on whose build failed, nothing else comes. One whose request was closed is left from then on.
    /// None comes of a commit that [`Way::same_program`] tells.
    fn newest(
        &self,
        (named, checked): (&Commit, &OnMain<'_>),
        known: &mut Known,
    ) -> Result<Comes, Refusal> {
        let main = self.main();
        let url = named.url();
        let tip = self.tip(named)?;
        let tip =
            tip.ok_or_else(|| Refusal::new(format!("{} has no main", named.repo)))?;
        let tags = Tags::of(&main.git(&["ls-remote", "--tags", &url])?);
        let merged =
            self.update
                .github
                .merged(&named.repo, tip.as_str(), Some(&named.rev));
        let mut merged = merged.map_err(Refusal::of)?;
        if merged.is_empty() {
            return Ok(Comes::Nothing);
        }
        let same = self.same_program(named, &tip)?;
        merged.retain(|landed| !same.contains(&landed.commit));
        if merged.is_empty() {
            return Ok(Comes::Same(tip));
        }
        let unproven = self.unproven()?;
        let mut without = Vec::new();
        for landed in merged {
            if known
                .left
                .get(&landed.commit)
                .is_some_and(|left| !left.again)
            {
                break;
            }
            let commit = Commit {
                repo: named.repo.clone(),
                rev: landed.commit.clone(),
            };
            let ours = self.ours(&commit)?;
            if ours.is_some() || unproven.as_ref() == Some(&landed.commit) {
                match self.standing(&commit, checked)? {
                    Standing::Dropped | Standing::Failed => continue,
                    Standing::Passed | Standing::UnderWay if ours.is_some() => {}
                    // The next call leaves a build that failed.
                    Standing::Passed | Standing::UnderWay => {
                        return Ok(Comes::Checks(Out {
                            version: Version::of_main(&landed.commit),
                            commit,
                        }));
                    }
                }
            }
            let version = match ours {
                Some(ours) => ours.version().clone(),
                None => {
                    let Some(version) = tags.version(&landed.commit) else {
                        without.push(landed.commit);
                        continue;
                    };
                    let release = ReleaseRef {
                        repo: named.repo.clone(),
                        tag: version.to_string(),
                    };
                    let published = self.update.github.published(&release);
                    if !published.map_err(Refusal::of)? {
                        without.push(landed.commit);
                        continue;
                    }
                    version
                }
            };
            if let Some(why) = self.closed(&commit, &version)? {
                known.tried();
                known.leave(&landed.commit, why);
                self.kept().keep_known(known)?;
                return Err(Refusal::new(format!(
                    "{} {WAITS}",
                    known.left[&landed.commit].why
                )));
            }
            return Ok(Comes::Out(Out { commit, version }));
        }
        let own = match self.builds_here()? {
            true if !without.is_empty() => checked.read()?.to_build(&without).cloned(),
            _ => None,
        };
        Ok(match own {
            Some(rev) => Comes::Own(Out {
                version: Version::of_main(&rev),
                commit: Commit {
                    repo: named.repo.clone(),
                    rev,
                },
            }),
            None => Comes::Nothing,
        })
    }

    /// The commits after `named`, up to `tip`, whose program is that of `named`: those before the first one that changes a
    /// file outside `.github/` and the `tests/` of a crate.
    fn same_program(&self, named: &Commit, tip: &Sha) -> Result<BTreeSet<Sha>, Refusal> {
        let history = self.history(named)?;
        // A moved file counts at both its places.
        let told = GitIn::of(&history, self.update.env).git(&[
            "log",
            "--reverse",
            "--first-parent",
            "--diff-merges=first-parent",
            "--no-renames",
            "--name-only",
            "--format=%x00%H",
            &format!("{}..{tip}", named.rev),
        ])?;
        let is_beside = |path: &str| {
            let in_crate = path.strip_prefix("crates/");
            let in_crate = in_crate.and_then(|below| below.split_once('/'));
            path.starts_with(".github/")
                || in_crate.is_some_and(|(_, file)| file.starts_with("tests/"))
        };
        let mut same = BTreeSet::new();
        for commit in told.split('\0').skip(1) {
            let mut lines = commit.lines().filter(|line| !line.is_empty());
            let rev = lines.next().unwrap_or_default();
            if !lines.all(is_beside) {
                break;
            }
            same.insert(rev.parse().map_err(Refusal::of)?);
        }
        Ok(same)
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

    /// Removes what the versions before `serves` left: the program that this machine built of each, the whole folder of one
    /// that [`Versions::STAY`] newer ones came after, and each compiler that no version with a folder names. The version to
    /// which a way back leads keeps its folder and its program, and so does one whose request is open. Refused where GitHub
    /// does not tell of a request.
    pub(crate) fn drops_old(&self, serves: &Commit) -> Result<(), Refusal> {
        let proofs = self.proofs();
        let versions = proofs.versions();
        let there: BTreeSet<Sha> = versions.commits()?.into_iter().collect();
        if there.iter().all(|rev| *rev == serves.rev) {
            return Ok(());
        }
        let main = self.main();
        let head = main.commit(&ORIGIN_MAIN)?;
        let back = Next::of(&To::Back, &main, versions, (&head, serves))?;
        let history = self.history(serves)?;
        let history = GitIn::of(&history, self.update.env);
        // Those that serve no more, the newest first: a newer one than `serves` is not among them.
        let past = history.git(&["rev-list", "--topo-order", serves.rev.as_str()])?;
        let past = past.lines().filter_map(|line| line.parse::<Sha>().ok());
        let past = past.filter(|rev| *rev != serves.rev && there.contains(rev));
        let mut old = Vec::new();
        for (newer, rev) in (1..).zip(past) {
            let goes = match newer >= Versions::STAY {
                true => Goes::Folder,
                false => Goes::Program,
            };
            let has_any = goes == Goes::Folder || versions.has_built(&rev);
            if rev == back.commit.rev || !has_any {
                continue;
            }
            let commit = Commit {
                repo: serves.repo.clone(),
                rev,
            };
            let request = proofs.kept::<PullRequestRef>(&commit, REQUEST)?;
            old.push((commit.rev, goes, request));
        }
        let asked: Vec<_> = old.iter().filter_map(|(.., pr)| pr.clone()).collect();
        let states = self.update.github.pr_states(&asked);
        let states = states.and_then(Answers::whole).map_err(Refusal::of)?;
        for (rev, goes, request) in &old {
            let is_over = request.as_ref().is_none_or(|request| {
                matches!(states.get(request), Some(PrState::Closed | PrState::Merged))
            });
            match goes {
                _ if !is_over => {}
                Goes::Folder => versions.forget(rev)?,
                Goes::Program => versions.drop_built(rev)?,
            }
        }
        self.drops_compilers(&history)
    }

    /// Removes each compiler that no version with a folder names in its commit, by `history`. All stay while a build or the
    /// tests for macOS go on: the commit of these may have no folder yet. All stay too where one names a compiler that this
    /// program does not know: the version after this one may have laid it already.
    fn drops_compilers(&self, history: &GitIn<'_>) -> Result<(), Refusal> {
        let Some(toolchains) = &self.update.toolchains else {
            return Ok(());
        };
        let (Some(build), Some(tests)) =
            (self.locks_build()?, self.locks_free(fencetests::LOCK)?)
        else {
            return Ok(());
        };
        let kept = self.proofs().versions().commits()?;
        let files: String = kept
            .iter()
            .map(|rev| format!("{rev}:{COMPILER}\n"))
            .collect();
        let told = history.fed(&["cat-file", "--batch-check=%(objectname)"], &files)?;
        // Git tells of a commit without the file in words, and most commits have the same one.
        let texts: BTreeSet<Sha> =
            told.lines().filter_map(|line| line.parse().ok()).collect();
        let mut named = Vec::new();
        for text in &texts {
            let text = history.git(&["cat-file", "blob", text.as_str()])?;
            let Ok(compiler) = Compiler::named_in(&text) else {
                return Ok(());
            };
            named.push(compiler);
        }
        toolchains.keep(&named).map_err(Refusal::of)?;
        drop((build, tests));
        Ok(())
    }

    /// [`Kept::history`] of the company whose update this is.
    pub(crate) fn history(&self, of: &Commit) -> Result<PathBuf, Refusal> {
        self.kept().history(of)
    }

    /// What this machine keeps of what stopped the way.
    pub(crate) fn kept(&self) -> Kept<'_> {
        Kept::of(&self.update.checkout, self.update.env, &self.update.builds)
    }
}

/// What of a version before the one that serves is removed.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Goes {
    /// All that is kept of it.
    Folder,
    /// The program that this machine built of it.
    Program,
}

/// The refusal of an answer that nothing asked for.
const NO_QUESTION: &str = "nothing waits for --done or --again";
/// How the way goes on past a version that was left.
const WAITS: &str = "nothing newer comes before `co version next --done \"<what you did>\"`, which passes it over, or \
                     `co version next --again`, which tries it anew";

impl Known {
    /// Keeps `what` as what was done about the note of each of `keys`.
    pub(crate) fn answers(&mut self, keys: impl Iterator<Item = String>, what: &str) {
        self.notes.extend(keys.map(|key| (key, what.to_owned())));
    }

    /// Leaves `version` for `why`, unless it was left before.
    fn leave(&mut self, version: &Sha, why: String) {
        let left = Left {
            why,
            done: None,
            again: false,
        };
        self.left.entry(version.clone()).or_insert(left);
    }

    /// Forgets what was to be tried anew, once a trial ended; whether there was any.
    fn tried(&mut self) -> bool {
        let before = self.left.len();
        self.left.retain(|_, left| !left.again);
        self.left.len() < before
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
