//! What `git push` has checked before it sends a branch: a run of the queue starts the checks of the commit on the other
//! machine, waits for them, and pushes that commit once they passed.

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
    Joins,
    Lane,
    Lanes,
    OfPush,
    Out,
    Seen,
    Silence,
    Starts,
    State,
    Target,
    Turn,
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
    cmd::shims::{
        git::RealGit,
        push_stop::Held,
    },
};

mod catch_up;

use catch_up::CatchUp;

/// Why the checks of a push never run on this machine.
const THERE: &str = "a push is checked on the other machine";
/// How often a look at the checks comes without news: a process that dies changes no file.
const LOOK: Duration = Duration::from_secs(30);
/// How long the push itself may take, its hook's search with it.
const PUSH: Duration = Duration::from_secs(600);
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
                self.says(&format!(
                    "co: not pushed yet: run {} checks {} since {}. A message tells you when it is pushed.\n",
                    old.entry.id,
                    commit.short_sha(),
                    old.entry.added
                ));
                return Ok(Next::Ends(ExitCode::from(QUEUED)));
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
        let id = queue.start(sends)?;
        self.says(&format!(
            "co: not pushed yet: run {id} checks {}. A message tells you when it is pushed, or what failed. Go on, and keep \
             the clone until then.\n",
            commit.short_sha()
        ));
        Ok(Next::Ends(ExitCode::from(QUEUED)))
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
        let (cleared, asked) = match push.checks() {
            Ok(Checks::Cleared(cleared, asked)) => (cleared, asked),
            Ok(Checks::Failed(failed)) => {
                return push.ends(turn, false, &push.not_pushed(&failed))
            }
            Err(why) => {
                return push.ends(turn, false, &push.not_pushed(&format!("- {why}\n")))
            }
        };
        turn.clears(cleared.clone())?;
        // The clone still knows what its branch held before.
        let reached = push.reached();
        match push.sent() {
            Ok(()) => {
                let pushed = push.pushed(&cleared);
                push.ends(turn, true, &format!("{pushed}{asked}{reached}"))
            }
            Err(why) => push.ends(
                turn,
                false,
                &format!(
                    "**Not pushed: {push}.** Its checks are over, and git or a rule refused the push. `git push` again starts \
                     no check anew where they passed:\n\n{why}"
                ),
            ),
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
enum Checks {
    /// The commit may go. What the lints ask its author all the same, below the words of the push.
    Cleared(Cleared, String),
    /// These failed, each with its places.
    Failed(String),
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
    /// Runs the checks step by step, those of one step whatever becomes of the others.
    fn checks(&self) -> Result<Checks, Refusal> {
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
        let (mut untold, mut asked) = (None, String::new());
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
            let mut runs = Vec::new();
            for what in self.jobs(whats)? {
                let words = what.said();
                match self.queue.start(what) {
                    Ok(run) => runs.push(run),
                    Err(why) => {
                        let _ = writeln!(failed, "- `{words}` did not start: {why}");
                    }
                }
            }
            let (ended, is_silent) = self.ended(&runs)?;
            for seen in ended {
                if seen.state != State::Ended(End::Passed) {
                    failed.push_str(&self.failed(&seen));
                }
            }
            if is_built_here {
                let finds = self.finds();
                if let Some(refused) = finds.refused {
                    let _ = write!(failed, "\nThe lints refuse:\n\n{refused}");
                }
                asked = finds.asked;
            }
            if !failed.is_empty() {
                return Ok(Checks::Failed(failed));
            }
            if is_silent {
                let why = format!(
                    "the other machine took none of its checks for {:#}",
                    self.lanes.push_waits()
                );
                return Ok(Checks::Cleared(Cleared::Unchecked(why), asked));
            }
        }
        let cleared = match untold {
            Some(why) => Cleared::Unchecked(format!("no test ran: {why}")),
            None => cleared,
        };
        Ok(Checks::Cleared(cleared, asked))
    }

    /// What the lints find by the build that Clippy made of the commit here. What they ask stands below the words of the push.
    /// A fault of theirs holds no push: the request stays a draft until they looked.
    fn finds(&self) -> Finds {
        let built = Built::of(self.queue.company, self.what);
        let finds = built.and_then(|built| match built {
            Some(built) => built.finds(self.to),
            None => Ok(Finds::default()),
        });
        match finds {
            Ok(finds) if finds.asked.is_empty() => finds,
            Ok(Finds { refused, asked }) => Finds {
                refused,
                asked: format!("\n\n**The lints ask:**\n\n{asked}"),
            },
            Err(why) => Finds {
                refused: None,
                asked: format!("\n\nThe lints did not look: {why}"),
            },
        }
    }

    /// What reaches the code that it changes, with the question that goes with it; empty where nothing does.
    fn reached(&self) -> String {
        let built = Built::of(self.queue.company, self.what);
        let reached = built.and_then(|built| match built {
            Some(built) => built.reached(self.to),
            None => Ok(None),
        });
        match reached {
            Ok(Some(reached)) => format!(
                "\n\n**Is all done that hangs on this change?** These ways lead to what it changes. Look at each, and push what is \
                 missing:\n\n{reached}"
            ),
            Ok(None) => String::new(),
            Err(why) => {
                format!("\n\nWhat reaches the code that it changes is not known: {why}")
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
            let (open, over): (Vec<Seen>, Vec<Seen>) =
                seen.into_iter().partition(|seen| seen.state.open());
            let is_silent = silence.lasts(&open, Instant::now())
                >= self.lanes.push_waits().unsigned_abs();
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
        let places = JobLog(&output).places();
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

    fn not_pushed(&self, failed: &str) -> String {
        format!(
            "**Not pushed: {self}.** Mend this, commit and `git push` again:\n\n{failed}"
        )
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
            "**Pushed: {self}**, {how}. Next, for a branch without a pull request: `gh pr create`, then `co pr link`."
        )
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

    /// Ends the run, whose owner reads `text`.
    fn ends(&self, turn: Turn, passed: bool, text: &str) -> Result<ExitCode, Refusal> {
        io::Write::write_all(&mut io::stdout(), format!("{text}\n").as_bytes())
            .map_err(|error| Refusal::new(format!("the run's log: {error}")))?;
        turn.telling(text.to_owned()).worked(passed, &SystemClock)?;
        Ok(ExitCode::SUCCESS)
    }
}
