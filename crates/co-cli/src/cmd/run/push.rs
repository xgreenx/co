//! What `git push` has checked before it sends a branch: a run of the queue starts the checks of the commit on the other
//! machine, waits for them, and pushes that commit once they passed. The call waits for that run and prints its end.

use std::{
    ffi::OsString,
    fmt::{
        self,
        Write as _,
    },
    io,
    path::Path,
    process::ExitCode,
    sync::mpsc::{
        self,
        RecvTimeoutError,
    },
    time::{
        Duration,
        Instant,
    },
};

use co_command::git::{
    GitCall,
    GitShim,
    Pinned,
    PushWords,
    Sent,
    Would,
};
use co_core::{
    Clock as _,
    GitDir,
    Refusal,
    Repo,
    RoleKey,
    Sha,
    ShortSha as _,
    SystemClock,
    company::places,
};
use co_run::{
    Adder,
    Cleared,
    End,
    Entry,
    Files,
    Goes,
    JoinedInto,
    Joins,
    Lane,
    Lanes,
    OfPush,
    Out,
    Reader,
    Runners,
    Seen,
    Silence,
    Starts,
    State,
    Target,
    Turn,
    Unsent,
    What,
};
use co_watch::{
    kernel::Kernel,
    runwatch::JobLog,
};

use super::{
    AddArgs,
    Changes,
    Found,
    Ground,
    HeadAsk,
    PushOf,
    Queue,
    StaffHold,
    Untold,
    built::{
        Built,
        Finds,
    },
    start::QUEUED,
    stopped::Stopped,
};
use crate::{
    Company,
    cmd::{
        company::Taking,
        shims::{
            git::RealGit,
            push_stop::Held,
        },
    },
};

mod awaited;
mod catch_up;

use awaited::Awaited;
use catch_up::CatchUp;

/// Why the checks of a push never run on this machine.
const THERE: &str = "a push is checked on the other machine";
/// How often a look at the checks comes without news: a process that dies changes no file.
const LOOK: Duration = Duration::from_secs(30);
/// How long the push itself may take, its hook's search with it.
const PUSH: Duration = Duration::from_secs(600);
/// What a push says of its wait.
const WAITS: &str = "This call ends once it is pushed or refused, and prints all that was found. Cut off, it loses nothing: a \
                     message tells the end then. Keep the clone until it is over.";
/// The same of a push that another member started, who alone gets that message.
const WAITS_ALONG: &str = "This call ends once it is pushed or refused, and prints all that was found. Cut off, it hears \
                           no more of it: push again.";
/// Why neither the lints nor the ways to a change can be told.
const NO_BUILD: &str = "this commit has no build here";
/// How many places of one failed check its message names.
const PLACES: usize = 40;

/// What becomes of a call of git once its push was looked at.
pub(crate) enum Next {
    /// git runs it.
    Goes(GitCall),
    /// It is over, with this exit code.
    Ends(ExitCode),
}

/// Where a call of git stands.
#[derive(Clone, Copy)]
pub(crate) struct Pushing<'a, 'e> {
    pub(crate) company: &'a Company<'e>,
    pub(crate) git: GitShim<'a>,
    pub(crate) cwd: &'a Path,
}

/// The commit that a push sends, and where it goes.
struct Checking<'a> {
    files: &'a Files,
    repo: &'a Repo,
    commit: &'a Sha,
    target: Target,
    /// The request that it joins commits into; none for any other push.
    joins: Option<JoinedInto>,
}

impl Pushing<'_, '_> {
    /// Has the commit checked that `call` would push. A call that is no push, and a push that nothing checks, goes on.
    pub(crate) fn checked(self, call: GitCall) -> Result<Next, Refusal> {
        let Some(words) = PushWords::of(&call) else {
            return Ok(Next::Goes(call));
        };
        if words.lacks_value {
            return Ok(Next::Goes(call));
        }
        let call = words.for_git(call);
        let folder = call.folder(self.cwd);
        let (Some(clone), Some(lanes)) =
            (GitDir::of(&folder), Lanes::if_there(self.company.build())?)
        else {
            return Ok(Next::Goes(call));
        };
        let repo = clone.repository(places(), &self.company.records_home()?);
        let steps = lanes.push(clone.checkout(), repo.as_ref());
        if words.is_dry() || words.deletes() {
            return Ok(Next::Goes(call));
        }
        for left in lanes.push_leaves(clone.checkout(), repo.as_ref()) {
            self.says(&format!(
                "co: `{left}` checks no push here: `programs` of `build/lanes.toml` does not name it. `push` in the \
                 repository's row says what does.\n"
            ));
        }
        if steps.is_empty() {
            return Ok(Next::Goes(call));
        }
        let (remote, sent) = match self.git.would(&call, &words, self.cwd)? {
            Would::Send(remote, sent) => (remote, sent),
            // git's own words say why, but where a signal ended it.
            Would::Fail(done) => {
                self.says(&String::from_utf8_lossy(&done.stdout));
                self.says(&String::from_utf8_lossy(&done.stderr));
                // The remote's end may write a line though a signal ended git.
                if let Some(signal) = done.signal {
                    self.says(&format!(
                        "co: nothing was sent: a signal ended git, {signal}\n"
                    ));
                }
                let code = done.code.and_then(|code| u8::try_from(code).ok());
                return Ok(Next::Ends(code.map_or(ExitCode::FAILURE, ExitCode::from)));
            }
        };
        let main = clone.origin_main().map(|main| main.name);
        let is_checked = |sent: &&Sent| {
            sent.branch()
                .is_some_and(|branch| main.as_deref() != Some(branch))
        };
        let branches: Vec<(&Sent, &Sha)> = sent
            .iter()
            .filter(is_checked)
            .filter_map(|sent| Some((sent, sent.commit.as_ref()?)))
            .collect();
        let Some(&(_, commit)) = branches.first() else {
            if !sent.is_empty() {
                self.unchecked("it sends no branch but the main one");
            }
            return Ok(Next::Goes(call));
        };
        let files = Files::at(clone.checkout(), repo, commit)?;
        let target = Target {
            remote,
            refs: sent.iter().map(|sent| sent.to.clone()).collect(),
        };
        let queue = Queue::of(self.company)?;
        let Some(repo) = files.repo.as_ref() else {
            self.unchecked("its clone comes from no repository of GitHub");
            return Ok(Next::Goes(call));
        };
        let checking = Checking {
            files: &files,
            repo,
            commit,
            target,
            joins: Taking::told(self.company.env())?,
        };
        if let Some(why) = &words.unchecked {
            if why.is_empty() {
                return Err(Refusal::new(
                    "nothing was sent: `-o unchecked=\"<why>\"` says why it goes without its checks",
                ));
            }
            let under_way = queue.runs.pushing(&checking.target)?;
            queue.unchecked(&checking, &call, why)?;
            self.unsent(&queue.replaced(&under_way, &checking)?);
            self.unchecked(why);
            return Ok(Next::Goes(call));
        }
        if words.is_of_every_branch()
            || branches.iter().any(|(_, other)| *other != commit)
        {
            return Err(Refusal::new(
                "nothing was sent: the checks run on one commit. Push each branch by itself, `git push <remote> <branch>`",
            ));
        }
        if queue.is_cleared(&checking)? {
            return Ok(Next::Goes(call));
        }
        if let Some(why) = queue.stays(&files, &steps, &lanes)? {
            self.unchecked(&why);
            return Ok(Next::Goes(call));
        }
        let under_way = queue.runs.pushing(&checking.target)?;
        for old in &under_way {
            let same = old.entry.what.commit.as_ref() == Some(commit)
                && old.entry.target() == Some(&checking.target);
            if same {
                let id = old.entry.id;
                let caller = queue.company.caller(queue.company.reader()?)?;
                let is_own = old.entry.what.owner == caller;
                let reader = is_own.then(|| queue.runs.reader(id)).transpose()?;
                let waits = if is_own { WAITS } else { WAITS_ALONG };
                self.says(&format!(
                    "co: not pushed yet: run {id} checks {} since {}. {waits}\n",
                    commit.short_sha(),
                    old.entry.added
                ));
                return Ok(Next::Ends(self.waits(&queue, id, reader)));
            }
        }
        let remote = match &words.remote {
            Some(remote) => remote.to_string_lossy().into_owned(),
            None => self.git.default_remote(&call)?,
        };
        let refs = self.pinned(&call, &remote, &sent)?;
        let push = words.of_refs(&call, &remote, &refs);
        let sends = queue.sends(&checking, &push)?;
        if words.sets_upstream() {
            self.git.follow(&call, &remote, &sent)?;
        }
        if let ([(only, _)], Some(main)) = (branches.as_slice(), main.as_deref())
            && let Some(branch) = only.branch()
        {
            let place = (self.git, &call, clone.checkout());
            // A hint alone: the push goes on without it.
            match CatchUp::of(place, (branch, commit), main) {
                Ok(Some(hint)) => self.says(&format!("co: {hint}\n")),
                Ok(None) => {}
                Err(error) => {
                    tracing::warn!(%error, "whether a push only takes the main branch in is not known");
                }
            }
        }
        // Nothing refuses it from here on, so the one under way goes only for one that starts.
        self.unsent(&queue.replaced(&under_way, &checking)?);
        let place = queue.runs.add(sends, SystemClock.now().into())?;
        // It reads along before the run begins, so no message is ahead of it.
        let reader = queue.runs.reader(place.id())?;
        let id = Queue::begun(place)?;
        self.says(&format!(
            "co: not pushed yet: run {id} checks {}. {WAITS}\n",
            commit.short_sha()
        ));
        Ok(Next::Ends(self.waits(&queue, id, Some(reader))))
    }

    /// The exit code of a push that run `id` makes, once that is over; [`QUEUED`] where its end cannot be waited for.
    fn waits(&self, queue: &Queue<'_, '_>, id: u64, reader: Option<Reader>) -> ExitCode {
        let runs = &queue.runs;
        let later = match reader {
            Some(_) => "a message tells the end",
            None => "`git push` again tells the end",
        };
        Awaited { runs, id, reader }.ends().unwrap_or_else(|why| {
            self.says(&format!("co: {later} of run {id}: {why}\n"));
            ExitCode::from(QUEUED)
        })
    }

    /// Each ref of `sent` with what is sent there, a branch by its commit, and what a forced one must still hold there.
    fn pinned<'s>(
        &self,
        call: &GitCall,
        remote: &str,
        sent: &'s [Sent],
    ) -> Result<Vec<Pinned<'s>>, Refusal> {
        let forced = || {
            sent.iter()
                .filter_map(|sent| Some((sent.to.as_str(), sent.over.as_deref()?)))
        };
        let names: Vec<&str> = forced().map(|(name, _)| name).collect();
        let there = self.git.there(call, remote, &names)?;
        let moved = |(name, over): &(&str, &str)| {
            !there
                .get(name)
                .is_some_and(|id| id.to_string().starts_with(over))
        };
        if let Some((name, over)) = forced().find(moved) {
            return Err(Refusal::new(format!(
                "nothing was sent: {name} held {over} when git compared the two, and holds another commit since. Fetch it, look \
                 at what came, and push again"
            )));
        }
        let pinned = sent.iter().map(|sent| {
            let commit = sent.commit.as_ref().map(Sha::to_string);
            Pinned {
                sent,
                from: commit.unwrap_or_else(|| sent.from.clone()),
                replaces: there.get(sent.to.as_str()).cloned(),
            }
        });
        Ok(pinned.collect())
    }

    /// Tells what each push of `replaced` would have sent beside the refs of the new one.
    fn unsent(&self, replaced: &[(u64, Target)]) {
        for (id, unsent) in replaced {
            self.says(&format!(
                "co: this push takes the place of run {id}, so nothing sends {unsent} any more. Push it again.\n"
            ));
        }
    }

    fn unchecked(&self, why: &str) {
        self.says(&format!("co: this push is not checked: {why}\n"));
    }

    fn says(&self, text: &str) {
        // Standard error may be closed; the exit code still says what became of the push.
        io::Write::write_all(&mut io::stderr(), text.as_bytes()).ok();
    }
}

impl Queue<'_, '_> {
    /// The run that checked the commit of `files` for its push by exactly `command`; none where that did not pass.
    pub(crate) fn push_ran(
        &self,
        command: &[String],
        files: &Files,
        lanes: &Lanes,
    ) -> Result<Option<u64>, Refusal> {
        let steps = lanes.push(&files.clone, files.repo.as_ref());
        let is_check = steps.iter().flatten().any(|check| check == command);
        let (Some(repo), Some(commit)) = (&files.repo, &files.commit) else {
            return Ok(None);
        };
        if !is_check || !files.is_committed()? {
            return Ok(None);
        }
        let cleared =
            self.runs
                .cleared(repo, commit, files.committed_at(SystemClock.now())?)?;
        let Some((push, Cleared::Passed)) = cleared else {
            return Ok(None);
        };
        // The settings may name another command since that push.
        let mut checks = self.runs.checks_of(push.id)?.into_iter();
        Ok(checks
            .any(|check| check.what.command == command)
            .then_some(push.id))
    }

    /// Why the checks of a push of `files` cannot run on the other machine; none where they can.
    pub(crate) fn stays(
        &self,
        files: &Files,
        steps: &[Vec<Vec<String>>],
        lanes: &Lanes,
    ) -> Result<Option<String>, Refusal> {
        let (Some(repo), Some(commit), Some(command)) =
            (&files.repo, &files.commit, steps.iter().flatten().next())
        else {
            return Ok(Some(
                "it is of no commit of a repository of GitHub".to_owned(),
            ));
        };
        let what = What {
            tree: Some(files.tree.clone()),
            server: Some(THERE.to_owned()),
            lane: Lane::Away,
            ..self.asked((repo, &files.clone, commit), command.clone())?
        };
        if !lanes.leaves(&what) {
            return Ok(Some(
                "the runs of its repository stay on this machine".to_owned(),
            ));
        }
        Ok(match self.goes(&what, lanes) {
            Goes::There => None,
            Goes::Here(why) | Goes::Not(why) => Some(why),
        })
    }

    /// Whether the commit went through its checks.
    fn is_cleared(&self, checking: &Checking<'_>) -> Result<bool, Refusal> {
        let since = checking.files.committed_at(SystemClock.now())?;
        let cleared = self.runs.cleared(checking.repo, checking.commit, since)?;
        Ok(matches!(
            cleared,
            Some((_, Cleared::Passed | Cleared::Nothing))
        ))
    }

    /// `words` over `commit` of `repo`, held by `clone`, as the caller asks for it.
    fn asked(
        &self,
        (repo, clone, commit): (&Repo, &Path, &Sha),
        words: Vec<String>,
    ) -> Result<What, Refusal> {
        let store = self.company.reader()?;
        let owner = self.company.caller(store)?;
        let role = store
            .roster()?
            .member(&owner)
            .map(|member| RoleKey::from(member.role.as_str()));
        let row = Stopped::one_row(store, &owner)?;
        let (task, row) = row.unzip();
        Ok(What {
            owner,
            task,
            row,
            adder: Adder { role, sends: false },
            ..What::by_itself((repo, clone, commit), words)
        })
    }

    /// The run that has the commit of `checking` checked and then makes `push`, whose words its file and the lists hold.
    fn sends(&self, checking: &Checking<'_>, push: &GitCall) -> Result<What, Refusal> {
        if let Some(sign_in) = push.sign_in() {
            return Err(Refusal::new(format!(
                "nothing was sent: the queue writes the words of a push down, and {sign_in}. A sign-in belongs into git's \
                 credential helper"
            )));
        }
        let words = push.words().map(|word| {
            word.to_str().map(str::to_owned).ok_or_else(|| {
                Refusal::new(format!(
                    "nothing was sent: `{}` is no UTF-8 text",
                    word.to_string_lossy()
                ))
            })
        });
        let words = [Ok("git".to_owned())].into_iter().chain(words);
        let of = (
            checking.repo,
            checking.files.clone.as_path(),
            checking.commit,
        );
        Ok(What {
            tree: Some(checking.files.tree.clone()),
            lane: Lane::Away,
            push: Some(OfPush::Sends(checking.target.clone())),
            joins: checking.joins.clone(),
            ..self.asked(of, words.collect::<Result<_, _>>()?)?
        })
    }

    /// Writes down that the commit of `checking` goes unchecked by `call`, and `why`.
    fn unchecked(
        &self,
        checking: &Checking<'_>,
        call: &GitCall,
        why: &str,
    ) -> Result<(), Refusal> {
        let what = self.sends(checking, call)?;
        let place = self.runs.add(what, SystemClock.now().into())?;
        let (mut turn, _) = place.taken(&self.runs)?;
        turn.clears(Cleared::Unchecked(why.to_owned()))?;
        turn.answered(format!("pushed unchecked: {why}"), &SystemClock)?;
        Ok(())
    }

    /// Takes each push of `under_way` out with its checks: the one of `checking` takes its place. Those that would have
    /// sent another ref too, with what nothing sends now.
    fn replaced(
        &self,
        under_way: &[Seen],
        checking: &Checking<'_>,
    ) -> Result<Vec<(u64, Target)>, Refusal> {
        let mut replaced = Vec::new();
        if under_way.is_empty() {
            return Ok(replaced);
        }
        let store = self.company.reader()?;
        let mut out = Out {
            by: self.company.caller(store)?,
            why: String::new(),
            at: SystemClock.now().into(),
        };
        for old in under_way {
            let id = old.entry.id;
            let target = old.entry.target();
            let unsent = target.and_then(|target| target.beyond(&checking.target));
            out.why = format!("{} is pushed in its place", checking.commit.short_sha());
            if let Some(unsent) = &unsent {
                let _ = write!(out.why, ", and nothing sends {unsent} any more");
            }
            if self.runs.take_out_open(id, &out)? {
                replaced.extend(unsent.map(|unsent| (id, unsent)));
            }
        }
        Ok(replaced)
    }

    /// Does the push of `entry`, whose place this process has: its checks, then the push.
    pub(crate) fn pushes(
        &self,
        entry: Entry,
        target: &Target,
    ) -> Result<ExitCode, Refusal> {
        let (id, what) = (entry.id, entry.what.clone());
        let lanes = Lanes::of(self.company.build())?;
        let stop = StaffHold::of(self.company, &what)?;
        let mut turn = Turn::take(self.runs.clone(), entry, io::stdin())?;
        if !turn.wait(lanes.places(), &stop, &Changes, &SystemClock)? {
            return Ok(ExitCode::SUCCESS);
        }
        let push = PushRun {
            queue: self,
            lanes: &lanes,
            id,
            what: &what,
            to: target,
        };
        let Checked {
            cleared,
            mut finds,
            is_built_here,
        } = push.checks(&mut turn).unwrap_or_else(|why| Checked {
            cleared: Err(Unsent::Checks),
            finds: vec![format!("- {why}")],
            is_built_here: false,
        });
        // The clone still knows what its branch held before.
        finds.extend(push.reached(is_built_here && cleared.is_err()));
        let joined = cleared.and_then(|cleared| match push.is_left_out() {
            Some(why) => Err(Unsent::Request(why)),
            None => Ok(cleared),
        });
        let cleared = match joined {
            Ok(cleared) => cleared,
            Err(unsent) => {
                let next = match &unsent {
                    Unsent::Checks | Unsent::Lints => {
                        "Mend what its checks found, commit and `git push` again."
                    }
                    Unsent::Request(why) => why,
                };
                let not_pushed = format!("**Not pushed: {push}.** {next}");
                return push.ends(turn.unsent(unsent), false, (not_pushed, finds));
            }
        };
        turn.clears(cleared.clone())?;
        match push.sent() {
            Ok(()) => push.ends(turn, true, (push.pushed(&cleared), finds)),
            Err(why) => {
                let not_pushed = format!(
                    "**Not pushed: {push}.** Its checks are over, and git or a rule refused the push. `git push` again starts \
                     no check anew where they passed:\n\n{why}"
                );
                push.ends(turn, false, (not_pushed, finds))
            }
        }
    }
}

/// A push whose turn has come.
struct PushRun<'a, 'c, 'e> {
    queue: &'a Queue<'c, 'e>,
    lanes: &'a Lanes,
    id: u64,
    what: &'a What,
    to: &'a Target,
}

/// What the checks of a push came to.
struct Checked {
    /// What lets the commit go, or what keeps it here.
    cleared: Result<Cleared, Unsent>,
    /// What they found, in their order: each that failed with its places, and what the lints refuse and ask.
    finds: Vec<String>,
    /// Whether a check was to build it on this machine, which tells the ways to what it changes.
    is_built_here: bool,
}

/// What it pushes, and where.
impl fmt::Display for PushRun<'_, '_, '_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let commit = self.what.commit.as_ref().map_or("", |sha| sha.short_sha());
        write!(f, "{commit} to {}", self.to)?;
        match &self.what.repo {
            Some(repo) => write!(f, " of {repo}"),
            None => Ok(()),
        }
    }
}

impl PushRun<'_, '_, '_> {
    /// Runs the checks step by step, each whatever becomes of the others: their author mends all that they find at once.
    fn checks(&self, turn: &mut Turn) -> Result<Checked, Refusal> {
        let commit = self.what.commit.clone();
        let commit = commit.ok_or_else(|| Refusal::new("the push is of no commit"))?;
        let files = Files::at(&self.what.clone, self.what.repo.clone(), &commit)?;
        let steps = self.lanes.push(&files.clone, files.repo.as_ref());
        // Its push had checks when it was queued: a clone that is gone names none.
        if steps.iter().all(Vec::is_empty) {
            return Err(Refusal::new(format!(
                "none of its checks is known any more: {} is gone, or `build/lanes.toml` names none for it",
                files.clone.display()
            )));
        }
        let ground = Ground {
            look: self.queue.look(&files.clone, self.lanes)?,
            files,
            heads: HeadAsk::default(),
        };
        let mut cleared = Cleared::Nothing;
        let (mut untold, mut silent) = (None, None);
        let (mut finds, mut has_failed) = (Vec::new(), false);
        let mut lints_refuse = false;
        let mut builds_here = false;
        for step in steps {
            let (mut whats, mut failed) = (Vec::new(), String::new());
            for command in step {
                let words = command.join(" ");
                let check = AddArgs {
                    server: Some(THERE.to_owned()),
                    push: Some(PushOf {
                        run: self.id,
                        owner: self.what.owner.clone(),
                    }),
                    ..AddArgs::of(
                        (self.what.task.clone(), self.what.row.clone()),
                        command,
                    )
                };
                match check.found(self.queue, self.lanes, &ground) {
                    Ok((_, Found::Runs(ready))) => {
                        cleared = Cleared::Passed;
                        whats.push(*ready.what);
                    }
                    // GitHub's jobs answer no check of a push.
                    Ok((_, Found::Nothing(_) | Found::Answered(_))) => {}
                    Ok((_, Found::Untold(Untold(why)))) => untold = Some(why),
                    Err(why) => {
                        let _ = writeln!(failed, "- `{words}` did not start: {why}");
                    }
                }
            }
            let is_built_here = whats.iter().any(|what| what.lane == Lane::Clippy);
            builds_here |= is_built_here;
            // An error holds the push as a failed check does, and hides nothing of what was found.
            let jobs = self.jobs(whats).unwrap_or_else(|why| {
                let _ = writeln!(failed, "- no check of this step started: {why}");
                Vec::new()
            });
            let mut runs = Vec::new();
            for what in jobs {
                let words = what.said();
                match self.queue.start(what) {
                    Ok(run) => runs.push(run),
                    Err(why) => {
                        let _ = writeln!(failed, "- `{words}` did not start: {why}");
                    }
                }
            }
            let (ended, is_silent) = self.ended(&runs).unwrap_or_else(|why| {
                let _ = writeln!(
                    failed,
                    "- how the checks of this step ended is not known: {why}"
                );
                (Vec::new(), false)
            });
            for seen in ended {
                if seen.state != State::Ended(End::Passed) {
                    failed.push_str(&self.failed(&seen));
                }
            }
            has_failed |= !failed.is_empty();
            finds.extend(Some(failed).filter(|failed| !failed.is_empty()));
            if is_built_here {
                let Finds { refused, asked } = self.finds();
                lints_refuse |= refused.is_some();
                let refused =
                    refused.map(|refused| format!("**The lints refuse:**\n\n{refused}"));
                finds.extend(refused);
                finds.extend(Some(asked).filter(|asked| !asked.is_empty()));
            }
            if let Err(error) = turn.found(Self::all(&finds)) {
                // Its end tells them all the same.
                tracing::warn!(id = self.id, %error, "co git push: what a step found is not told yet");
            }
            if is_silent {
                // It takes none of the later ones either.
                silent = Some(format!(
                    "the other machine took none of its checks for {:#}",
                    self.lanes.push_waits()
                ));
                break;
            }
        }
        let unchecked =
            silent.or_else(|| untold.map(|why| format!("no test ran: {why}")));
        if has_failed || lints_refuse {
            finds.extend(unchecked.map(|why| format!("Not all was checked: {why}")));
            return Ok(Checked {
                cleared: Err(match has_failed {
                    true => Unsent::Checks,
                    false => Unsent::Lints,
                }),
                finds,
                is_built_here: builds_here,
            });
        }
        Ok(Checked {
            cleared: Ok(unchecked.map_or(cleared, Cleared::Unchecked)),
            finds,
            is_built_here: builds_here,
        })
    }

    /// What the lints find by the build that Clippy made of the commit here; that they did not look, where the other machine
    /// ran it and there is none. A fault of theirs holds no push: the request stays a draft until they looked.
    fn finds(&self) -> Finds {
        let company = self.queue.company;
        let finds = Built::of(company, self.what).and_then(|built| match built {
            Some(built) => built.finds(self.to),
            None if company.lint_rules()?.ask() => Err(Refusal::new(NO_BUILD)),
            None => Ok(Finds::default()),
        });
        match finds {
            Ok(finds) if finds.asked.is_empty() => finds,
            Ok(Finds { refused, asked }) => Finds {
                refused,
                asked: format!("**The lints ask:**\n\n{asked}"),
            },
            Err(why) => Finds {
                refused: None,
                asked: format!("The lints did not look: {why}"),
            },
        }
    }

    /// What reaches the code that it changes, with the question that goes with it; none where nothing does. Where a check
    /// failed, the commit may have no build that tells it, which is said where one was `due`.
    fn reached(&self, due: bool) -> Option<String> {
        let built = Built::of(self.queue.company, self.what);
        let reached = built.and_then(|built| match built {
            Some(built) => built.reached(self.to),
            None if due => Err(Refusal::new(NO_BUILD)),
            None => Ok(None),
        });
        match reached {
            Ok(reached) => reached.map(|reached| format!(
                "**Is all done that hangs on this change?** These ways lead to what it changes. Look at each, and push what is \
                 missing:\n\n{reached}"
            )),
            Err(why) => {
                Some(format!("What reaches the code that it changes is not known: {why}"))
            }
        }
    }

    /// The runs that take a place for `checks`: one machine does those of a step one after another, by the first of them. A
    /// repository's own script gets each by itself.
    fn jobs(&self, checks: Vec<What>) -> Result<Vec<What>, Refusal> {
        let (mut jobs, mut together) = (Vec::new(), Vec::new());
        for check in checks {
            let starts =
                self.queue
                    .starts(check.repo.as_ref(), check.lane, self.lanes)?;
            match starts {
                Starts::There(_) if check.takes_place_there() => together.push(check),
                _ => jobs.push(check),
            }
        }
        jobs.extend(What::one_job(together));
        Ok(jobs)
    }

    /// Those of `runs` that ended, with those that their jobs do too, once each is over; and whether the other machine took
    /// none of the rest for [`Lanes::push_waits`], which are out then.
    fn ended(&self, runs: &[u64]) -> Result<(Vec<Seen>, bool), Refusal> {
        let (inputs, heard) = mpsc::channel();
        let unheard = |error: &dyn fmt::Display| {
            Refusal::new(format!("the queue is not followed: {error}"))
        };
        let kernel = Kernel::start(inputs).map_err(|error| unheard(&error))?;
        let queue = &self.queue.runs;
        kernel
            .follow(queue.folder())
            .map_err(|error| unheard(&error))?;
        let mut silence = Silence::default();
        loop {
            let seen: Vec<Seen> = runs
                .iter()
                .map(|id| queue.one(*id))
                .collect::<Result<_, _>>()?;
            let is_silent = silence.lasts(&seen, Instant::now())
                >= self.lanes.push_waits().unsigned_abs();
            let (open, over): (Vec<Seen>, Vec<Seen>) =
                seen.into_iter().partition(|seen| seen.state.open());
            if is_silent {
                let out = Out {
                    by: self.what.owner.clone(),
                    why: "the other machine is silent".to_owned(),
                    at: SystemClock.now().into(),
                };
                for seen in &open {
                    queue.take_out_open(seen.entry.id, &out)?;
                }
            }
            if is_silent || open.is_empty() {
                let mut checks = Vec::new();
                for seen in over {
                    let carried = queue.carried(&seen.entry)?;
                    checks.push(seen);
                    checks.extend(carried);
                }
                return Ok((checks, is_silent && !open.is_empty()));
            }
            let next = LOOK.min(self.lanes.push_waits().unsigned_abs());
            match heard.recv_timeout(next) {
                Ok(_) | Err(RecvTimeoutError::Timeout) => {}
                Err(error @ RecvTimeoutError::Disconnected) => {
                    return Err(unheard(&error))
                }
            }
        }
    }

    /// The check `seen` with each place of its output that failed.
    fn failed(&self, seen: &Seen) -> String {
        let id = seen.entry.id;
        let output = self.queue.runs.output(id).unwrap_or_default();
        let runners = Runners::readable(self.queue.company.build());
        let places = JobLog(&output).places(&runners);
        let mut said = format!(
            "- `{}`: run {id} {}; its output: {}\n",
            seen.entry.what.said(),
            seen.state,
            self.queue.runs.log(id).display()
        );
        if let Some(main) = Joins::main_of(&output) {
            let _ = writeln!(said, "  - tested as merged with main at {main}");
        }
        for place in places.iter().take(PLACES) {
            let _ = writeln!(said, "  - {place}");
        }
        if places.len() > PLACES {
            let _ = writeln!(said, "  - and {} more", places.len() - PLACES);
        }
        match self.queue.runs.mends(id) {
            Ok(Some(mends)) => {
                let _ = writeln!(said, "  - {}", mends.offer(id));
            }
            Ok(None) => {}
            Err(error) => {
                tracing::warn!(id, %error, "co run: what the compiler offers to rewrite does not read")
            }
        }
        said
    }

    fn pushed(&self, cleared: &Cleared) -> String {
        let mut how = match cleared {
            Cleared::Passed => "each check passed".to_owned(),
            Cleared::Nothing => "no check had anything to run on it".to_owned(),
            Cleared::Unchecked(why) => {
                format!("unchecked, since {why}: the checks on GitHub tell what fails")
            }
        };
        let (clone, repo) = (&self.what.clone, self.what.repo.as_ref());
        for left in self.lanes.push_leaves(clone, repo) {
            let _ = write!(how, "; `{left}` did not run, since `programs` lacks it");
        }
        format!(
            "**Pushed: {self}**, {how}. Next, for a branch without a pull request: `gh pr create`, then `co pr hand <link>`."
        )
    }

    /// Why its commits no longer go into the request that they were to join: the checks took minutes, in which that may have
    /// turned ready or merged. None for any other push.
    fn is_left_out(&self) -> Option<String> {
        let joins = self.what.joins.as_ref()?;
        let taking = Taking {
            company: self.queue.company,
            request: &joins.request,
        };
        taking.refuses(joins.only).unwrap_or_else(|why| {
            Some(format!(
                "Whether {} still takes commits in did not read: {why}. Join them again.",
                joins.request
            ))
        })
    }

    /// Pushes the commit from its clone, judged as each push of a member is. No session runs it, so the owner's stop is asked
    /// of the member whose push it is.
    fn sent(&self) -> Result<(), Refusal> {
        let (company, clone) = (self.queue.company, &self.what.clone);
        let place = [OsString::from("-C"), clone.into()];
        let words = self.what.command.iter().skip(1).map(OsString::from);
        let call = GitCall::of(place.into_iter().chain(words));
        let git = RealGit::of(company, clone)?
            .ok_or_else(|| Refusal::new("no git on PATH besides its shim"))?;
        let git = git.shim();
        let call = git.judged(call)?;
        let owner = Some(self.what.owner.as_str());
        if let Some(refusal) = Held::by_the_stop(company, (&call, clone), owner)? {
            return Err(refusal);
        }
        let done = git.run(PUSH, &call)?;
        match done.succeeded() {
            true => Ok(()),
            false => Err(Refusal::new(format!(
                "{}\n{}",
                String::from_utf8_lossy(&done.stdout).trim(),
                done.said()
            ))),
        }
    }

    /// The `finds` as one text; none without any.
    fn all(finds: &[String]) -> Option<String> {
        let finds: Vec<_> = finds.iter().map(|find| find.trim_end()).collect();
        Some(finds.join("\n\n")).filter(|finds| !finds.is_empty())
    }

    /// Ends the run, whose owner reads `text` of its end and what was found. The text says where all of that stands: a pipe
    /// may have cut it off.
    fn ends(
        &self,
        turn: Turn,
        passed: bool,
        (text, finds): (String, Vec<String>),
    ) -> Result<ExitCode, Refusal> {
        let finds = Self::all(&finds);
        let text = match &finds {
            None => text,
            Some(_) => {
                let log = self.queue.runs.log(self.id);
                format!("{text}\n\nAll that was found: {}", log.display())
            }
        };
        io::Write::write_all(
            &mut io::stdout(),
            format!("{}\n\n{text}\n", finds.as_deref().unwrap_or_default()).as_bytes(),
        )
        .map_err(|error| Refusal::new(format!("the run's log: {error}")))?;
        turn.telling(text, finds).worked(passed, &SystemClock)?;
        Ok(ExitCode::SUCCESS)
    }
}
