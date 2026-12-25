//! `co version`: a version of co goes live, or the one before it comes back. Each run goes on from where things stand, as
//! GitHub, the main checkout and `bin` say: it tries the version with its pin, opens the request that names it, merges
//! it once its approvals are in, updates, and looks at what serves. It stops at the first step that fails, and says which.

use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::str::FromStr;
use std::time::Duration;

use clap::Args;
use co_core::company::{PROGRAM_REPOSITORY, Settings};
use co_core::{
    Build, Clock as _, Command, CommandRunner as _, Done, IfThere as _, Refusal, Replace as _, Sha, ShortSha as _,
    System, SystemClock,
};
use co_github::Commit;
use co_messages::queue::QueueCheck;
use co_store::store::Store;
use co_sys::FileLock;
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};

use super::beside::ACTS;
use super::faults::Faults;
use super::fetch::{Release, Version};
use super::live::{CompanyRequests, Requests};
use super::main_git::MainGit;
use super::pin::{FOLDER, PIN, Pin};
use super::{BUILDS, BUILT, CURRENT, CompanyDaemon, MIN_FREE, SETTINGS, Tree, Update};
use crate::cmd::msg::Print as _;
use crate::{Checked, Command as CliCommand, Context};

/// The settings of a version's trial and of the look at it, in the build folder.
const FILE: &str = "version.toml";
/// The lock file of the pin's workspace.
const LOCKED: &str = "build/co/Cargo.lock";
/// How long one command of a trial or a look may take.
const TRIED: Duration = Duration::from_secs(60 * 60);
/// The variable that names a trial's command the program under trial.
const PROGRAM: &str = "CO_TRIED";
/// The variable that names the number of the version that passed to a command.
const NUMBER: &str = "CO_VERSION";

/// `co version`.
#[derive(Debug, Args)]
pub struct VersionArgs {
    /// The version to bring live, such as 0.3.0, or `back` for the one before the version that main names.
    pub to: To,
}

/// Where a version goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum To {
    /// To this one.
    Version(Version),
    /// To the one before.
    Back,
}

impl FromStr for To {
    type Err = String;

    fn from_str(text: &str) -> Result<To, String> {
        match text {
            "back" => Ok(To::Back),
            version => version.parse().map(To::Version),
        }
    }
}

impl fmt::Display for To {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            To::Version(version) => version.fmt(f),
            To::Back => f.write_str("back"),
        }
    }
}

/// A step, by the name its failure is told with.
#[derive(Clone, Copy, Debug)]
enum Stage {
    Checks,
    Fetch,
    Pin,
    Trial,
    Request,
    Merge,
    Install,
    Look,
}

impl fmt::Display for Stage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Stage::Checks => "checks",
            Stage::Fetch => "fetch",
            Stage::Pin => "pin",
            Stage::Trial => "trial",
            Stage::Request => "request",
            Stage::Merge => "merge",
            Stage::Install => "install",
            Stage::Look => "look",
        })
    }
}

/// Names the step that a refusal stopped.
trait At<T> {
    fn at(self, stage: Stage) -> Result<T, Refusal>;
}

impl<T, E: fmt::Display> At<T> for Result<T, E> {
    fn at(self, stage: Stage) -> Result<T, Refusal> {
        self.map_err(|why| Refusal::new(format!("stopped at the step `{stage}`: {why}")))
    }
}

/// `version.toml`: how a company tries a version and looks at it once it serves.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Trials {
    /// The commands that try a version before its request is opened, each as its words, in a checkout that names it.
    #[serde(default)]
    trial: Vec<Vec<String>>,
    /// The commands that look at the version once it serves, in the main checkout.
    #[serde(default)]
    look: Vec<Vec<String>>,
    /// The commands that run once a version passed its look, with its number in [`NUMBER`]. One that fails is told of, and
    /// the version stays live.
    #[serde(default)]
    passed: Vec<Vec<String>>,
    /// The log whose new faults are named; without it none is read.
    log: Option<Log>,
}

/// The log that a look reads.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct Log {
    /// The file, from the company's work folder.
    file: PathBuf,
    /// How long it is read after an install, and as long before.
    after: SignedDuration,
    /// Parts of the faults that every start brings: they are named and stop nothing.
    #[serde(default)]
    starts: Vec<String>,
}

impl Trials {
    /// Those in `build`; without the file nothing is tried and nothing looked at.
    pub fn of(build: &Build) -> Result<Trials, Refusal> {
        Ok(build.read_if_there(FILE)?.unwrap_or_default())
    }
}

/// What a trial passed on.
#[derive(Serialize, Deserialize)]
struct Tried {
    /// The commit of the request that names the version.
    head: Sha,
}

/// The way of a version into the main checkout and onto its services.
pub struct Way<'a> {
    /// The update that installs it.
    pub update: Update<'a>,
    /// Where the request is opened and merged.
    pub requests: &'a dyn Requests,
    /// The members' work folder, which holds the log.
    pub work: &'a Path,
}

impl CliCommand for VersionArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Forward
    }

    fn run(self, ctx: &mut Context<'_>, _checked: Checked<Self>) -> Result<ExitCode, Refusal> {
        let main = ctx.company.main_checkout()?;
        let tell = CompanyDaemon {
            tasks: Store::company_folder(&main),
        };
        let github = ctx.company.github()?;
        let env = ctx.company.env();
        let work = ctx.company.home()?.work();
        let way = Way {
            update: Update {
                checkout: main.clone(),
                builds: work.join(BUILDS),
                github: &github,
                env,
                tell: &tell,
                page: &tell,
                min_free: MIN_FREE,
            },
            requests: &CompanyRequests { main: &main, env },
            work: &work,
        };
        way.go(&self.to, ctx.out)?;
        Ok(ExitCode::SUCCESS)
    }
}

impl Way<'_> {
    /// Goes as far as it can, saying each step on `out`. Refused while another one is under way.
    pub fn go(&self, to: &To, out: &mut dyn Write) -> Result<(), Refusal> {
        let folder = self.folder();
        let unwritten = |e: io::Error| Refusal::new(format!("{}: {e}", folder.display()));
        fs::create_dir_all(&folder).map_err(unwritten)?;
        let (lock, under_way) = (folder.join("lock"), folder.join("under-way"));
        let Some(_held) = FileLock::try_open(&lock).map_err(unwritten)? else {
            let other = fs::read_to_string(&under_way).unwrap_or_default();
            return Err(Refusal::new(format!("`co version {}` is under way", other.trim())));
        };
        under_way.replace_with(to.to_string().as_bytes()).map_err(unwritten)?;
        self.locked(to, out)
    }

    fn locked(&self, to: &To, out: &mut dyn Write) -> Result<(), Refusal> {
        let main = self.main();
        let head = main.fetched().at(Stage::Checks)?;
        let named = Way::pin(&main.git(&["show", &format!("{head}:{PIN}")])?).at(Stage::Checks)?;
        // A pin that merged and does not serve yet goes first: `back` would else be read from it as if it did.
        if !self.serves(&named).at(Stage::Checks)? {
            out.print(format_args!("main names {named} already\n"))?;
            return self.install(&head, &named, to, out);
        }
        let next = Next::of(to, &main, (&head, &named)).at(Stage::Checks)?;
        if next.commit == named {
            return self.look(None, &named, to, out);
        }
        let ours = main.repository()?;
        let own = self.own(&next.commit);
        if let Some(request) = self.update.github.open_pr(&ours, &next.branch).at(Stage::Request)? {
            let request = request.to_string();
            let open = self.update.github.pull_request(Some(&request), None, main.main);
            let open = open.at(Stage::Request)?;
            let tried = fs::read(own.join("tried.json")).if_there().at(Stage::Merge)?;
            let tried: Option<Tried> = tried
                .map(|text| serde_json::from_slice(&text))
                .transpose()
                .at(Stage::Merge)?;
            if tried.is_none_or(|tried| tried.head != open.head_sha) {
                let why = format!(
                    "{request} stands at {}, which no trial of this machine passed: close it and call again",
                    open.head_sha
                );
                return Err(why).at(Stage::Merge);
            }
            self.requests.merge(&open.reference, &open.head_sha).at(Stage::Merge)?;
            out.print(format_args!("merged {request}\n"))?;
            let head = main.fetched().at(Stage::Install)?;
            return self.install(&head, &next.commit, to, out);
        }
        next.commit.prove(self.update.github).at(Stage::Checks)?;
        let link = self.offered(&next, out)?;
        out.print(format_args!(
            "{link} names {}\nonce the approvals that `co pr state {link}` asks for are in, run `co version {to}` again: \
             it merges the request and installs the version\n",
            next.commit
        ))
    }

    /// The folder of the trials, one for each commit.
    fn folder(&self) -> PathBuf {
        self.update.builds.join("versions")
    }

    /// The folder of the trial of `version`.
    fn own(&self, version: &Commit) -> PathBuf {
        self.folder().join(version.rev.as_str())
    }

    fn main(&self) -> MainGit<'_> {
        MainGit {
            main: &self.update.checkout,
            env: self.update.env,
        }
    }

    /// The commit that a pin's `manifest` names.
    fn pin(manifest: &str) -> Result<Commit, Refusal> {
        let pin = Pin::of(manifest).map_err(Refusal::of)?;
        pin.map(Pin::source)
            .ok_or_else(|| Refusal::new(format!("{PIN} pins no commit")))
    }

    /// Whether the main checkout pins `version` and its link leads to that program.
    fn serves(&self, version: &Commit) -> Result<bool, Refusal> {
        let checkout = &self.update.checkout;
        let link = fs::read_link(checkout.join("bin").join(CURRENT)).if_there();
        let link = link.map_err(|e| Refusal::new(format!("{CURRENT}: {e}")))?;
        let pinned = Way::pin(&self.main().git(&["show", &format!("HEAD:{PIN}")])?)?;
        Ok(pinned == *version && link == Some(Tree::in_files(checkout)?.binary().into()))
    }

    /// Makes the pin of `next` on `head` in a checkout of its own, tries it there and opens its request.
    fn offered(&self, next: &Next, out: &mut dyn Write) -> Result<String, Refusal> {
        let own = self.own(&next.commit);
        let main = self.main();
        let checkout = own.join("checkout");
        let bin = checkout.join("bin");
        fs::create_dir_all(&own).at(Stage::Pin)?;
        self.leave(&checkout).at(Stage::Pin)?;
        let shown = checkout.display().to_string();
        main.git(&["worktree", "add", "--quiet", "--detach", &shown, next.on.as_str()])
            .at(Stage::Pin)?;
        let there = MainGit {
            main: &checkout,
            env: self.update.env,
        };
        fs::create_dir_all(&bin).at(Stage::Pin)?;
        let laid = bin.join(CURRENT);
        match &next.made {
            Made::Release(version) => {
                let release = Release::unpinned(
                    version.clone(),
                    &next.commit,
                    self.update.github,
                    self.update.env,
                    &laid,
                );
                let release = release.at(Stage::Fetch)?;
                out.print(format_args!("fetched {version} with its signed record\n"))?;
                let manifest = checkout.join(PIN);
                let text = fs::read_to_string(&manifest).at(Stage::Pin)?;
                let text = release.pinned_in(&text, &next.named).at(Stage::Pin)?;
                fs::write(&manifest, text).at(Stage::Pin)?;
                let cargo = ["cargo", "update", "--quiet", "--workspace"].map(str::to_owned);
                self.ran(&cargo, &checkout.join(FOLDER), &[]).at(Stage::Pin)?;
            }
            Made::Merge(merge) => {
                there
                    .git(&["checkout", "--quiet", &format!("{merge}^"), "--", PIN, LOCKED])
                    .at(Stage::Pin)?;
                let before = self
                    .update
                    .checkout
                    .join("bin")
                    .join(Tree::in_files(&checkout)?.binary());
                fs::copy(&before, &laid)
                    .map_err(|e| format!("{}, the program before: {e}", before.display()))
                    .at(Stage::Fetch)?;
            }
        }
        // It reads the settings beside it and the tables in `build` beside its folder.
        let program = bin.join(Tree::in_files(&checkout)?.binary());
        fs::rename(&laid, &program).at(Stage::Pin)?;
        fs::copy(checkout.join(SETTINGS), Settings::beside(&program)).at(Stage::Pin)?;
        there.git(&["add", "--", PIN, LOCKED]).at(Stage::Pin)?;
        there
            .git(&["commit", "--quiet", "--signoff", "-m", &next.title()])
            .at(Stage::Pin)?;
        let tried = there.commit("HEAD").at(Stage::Pin)?;
        let mut commands = vec![vec![program.display().to_string(), "settings".to_owned()]];
        if checkout.join(ACTS).exists() {
            commands.push(
                [&program.display().to_string(), "settings", "acts", ACTS]
                    .map(str::to_owned)
                    .to_vec(),
            );
        }
        let trials = Trials::of(&Build::at(checkout.join(BUILT))).at(Stage::Trial)?;
        commands.extend(trials.trial.iter().cloned());
        for command in &commands {
            self.ran(command, &checkout, &[(PROGRAM, program.as_os_str().to_owned())])
                .at(Stage::Trial)?;
            out.print(format_args!("passed: {}\n", command.join(" ")))?;
        }
        let record = serde_json::to_vec(&Tried { head: tried.clone() }).at(Stage::Trial)?;
        own.join("tried.json").replace_with(&record).at(Stage::Trial)?;
        let to = format!("+{tried}:refs/heads/{}", next.branch);
        main.git(&["push", "--quiet", &main.address()?, &to])
            .at(Stage::Request)?;
        let body = next.body(&trials);
        let link = self
            .requests
            .open(&main.repository()?, &next.branch, &next.title(), &body);
        Ok(link.at(Stage::Request)?.to_string())
    }

    /// Takes away the checkout of a trial.
    fn leave(&self, checkout: &Path) -> Result<(), Refusal> {
        if checkout.exists() {
            let shown = checkout.display().to_string();
            self.main().git(&["worktree", "remove", "--force", &shown])?;
        }
        Ok(())
    }

    /// Brings `head`, which names `version`, into the main checkout, updates, and looks at what serves.
    fn install(&self, head: &Sha, version: &Commit, to: &To, out: &mut dyn Write) -> Result<(), Refusal> {
        let main = self.main();
        let branch = main.git(&["branch", "--show-current"]).at(Stage::Install)?;
        if branch.trim() != "main" {
            return Err(format!("the main checkout is on {:?}, not main", branch.trim())).at(Stage::Install);
        }
        let began = Timestamp::now();
        main.git(&["merge", "--ff-only", "--quiet", head.as_str()])
            .at(Stage::Install)?;
        // The hook of the merge may update too: this waits for that one and finds its work done.
        let mut said = Vec::new();
        let updated = self.update.run(out, &mut said);
        updated
            .map_err(|_| String::from_utf8_lossy(&said).trim().to_owned())
            .at(Stage::Install)?;
        out.print(format_args!("installed {version}\n"))?;
        self.leave(&self.own(version).join("checkout"))?;
        self.look(Some(began), version, to, out)
    }

    /// Looks at `version`, which serves: its own word on the settings, the company's looks, and, for one installed at
    /// `began`, the faults in the log that the time before has not.
    fn look(&self, began: Option<Timestamp>, version: &Commit, to: &To, out: &mut dyn Write) -> Result<(), Refusal> {
        let checkout = &self.update.checkout;
        let program = checkout.join("bin").join(CURRENT);
        let trials = Trials::of(&Build::at(checkout.join(BUILT))).at(Stage::Look)?;
        let reads = [program.display().to_string(), "settings".to_owned()];
        for command in [&reads[..]].into_iter().chain(trials.look.iter().map(Vec::as_slice)) {
            self.ran(command, checkout, &[(PROGRAM, program.as_os_str().to_owned())])
                .at(Stage::Look)?;
        }
        if let (Some(log), Some(began)) = (&trials.log, began) {
            out.print(format_args!("serves; its log is read in {:#}\n", log.after))?;
            // Nothing tells that a fault stays away: the time has to pass.
            SystemClock.sleep(log.after.try_into().unwrap_or_default());
            let new = log.new_faults(self.work, began).at(Stage::Look)?;
            let (start, other): (Vec<_>, Vec<_>) = new
                .into_iter()
                .partition(|fault| log.starts.iter().any(|known| fault.contains(known.as_str())));
            for fault in start {
                out.print(format_args!("as each start brings: {fault}\n"))?;
            }
            if !other.is_empty() {
                let why = format!(
                    "the log has faults that it had not before:\n{}\n`co version back` takes the version back",
                    other.join("\n")
                );
                return Err(why).at(Stage::Look);
            }
        }
        if let To::Version(number) = to {
            for command in &trials.passed {
                if let Err(why) = self.ran(command, checkout, &[(NUMBER, number.to_string().into())]) {
                    out.print(format_args!("live, but `{}` failed: {why}\n", command.join(" ")))?;
                }
            }
        }
        out.print(format_args!("live: {version}\n"))
    }

    /// Runs `command` in `folder` with `vars`; its words where it fails.
    fn ran(&self, command: &[String], folder: &Path, vars: &[(&str, OsString)]) -> Result<Done, Refusal> {
        let mut env = self.update.env.clone().real();
        for (name, value) in vars {
            env.0.insert(name.into(), value.clone());
        }
        let run = Command::new(command.iter().cloned(), TRIED).cwd(folder).env(env);
        Ok(System::default().run(&run).and_then(Done::checked)?)
    }
}

impl Log {
    /// The faults since `began` that the same time before it has not, each with its count.
    fn new_faults(&self, work: &Path, began: Timestamp) -> Result<Vec<String>, Refusal> {
        let file = work.join(&self.file);
        let log = fs::read(&file).map_err(|e| Refusal::new(format!("{}: {e}", file.display())))?;
        let log = String::from_utf8_lossy(&log);
        let before = Faults::between(&log, began - self.after, began);
        let since = Faults::between(&log, began, Timestamp::now());
        let new = since.new_since(&before);
        Ok(new
            .into_iter()
            .map(|(fault, count)| format!("{count} times: {fault}"))
            .collect())
    }
}

/// What the request of a version is made from.
enum Made {
    /// GitHub's release.
    Release(Version),
    /// The merge that moved the pin away from it.
    Merge(Sha),
}

/// The version to go to.
struct Next {
    /// The commit of origin's main that its request stands on.
    on: Sha,
    /// The version that main names there.
    named: Commit,
    commit: Commit,
    made: Made,
    /// The branch of its request.
    branch: String,
}

impl Next {
    /// That of `to`, where origin's main stands at `head`.
    fn of(to: &To, main: &MainGit<'_>, (head, named): (&Sha, &Commit)) -> Result<Next, Refusal> {
        match to {
            To::Version(version) => {
                let repo = PROGRAM_REPOSITORY.parse()?;
                let mut commit = Commit {
                    repo,
                    rev: head.clone(),
                };
                let tag = format!("refs/tags/{version}");
                let told = main.git(&["ls-remote", &commit.url(), &tag, &format!("{tag}^{{}}")])?;
                // The commit of a tag that is an object of its own stands on the line after it.
                let rev = told.lines().last().and_then(|line| line.split_whitespace().next());
                let rev = rev.ok_or_else(|| Refusal::new(format!("{} has no version {version}", commit.repo)))?;
                commit.rev = rev.parse().map_err(|e| Refusal::new(format!("{tag}: {e}")))?;
                Ok(Next {
                    on: head.clone(),
                    named: named.clone(),
                    commit,
                    made: Made::Release(version.clone()),
                    branch: format!("co-{version}"),
                })
            }
            To::Back => {
                let moved = main.git(&["log", "-1", "--first-parent", "--format=%H", head.as_str(), "--", PIN])?;
                let moved = main.commit(moved.trim())?;
                let before = main.git(&["show", &format!("{moved}^:{PIN}")])?;
                Ok(Next {
                    on: head.clone(),
                    named: named.clone(),
                    commit: Way::pin(&before)?,
                    branch: format!("co-back-{}", moved.short_sha()),
                    made: Made::Merge(moved),
                })
            }
        }
    }

    fn title(&self) -> String {
        let short = self.commit.rev.short_sha();
        match &self.made {
            Made::Release(version) => format!("chore(co): move co to {version}, {short}"),
            Made::Merge(_) => format!("chore(co): take co back to {short}"),
        }
    }

    fn body(&self, trials: &Trials) -> String {
        let why = match &self.made {
            Made::Release(version) => format!("The company's `co` moves to version {version}."),
            Made::Merge(merge) => format!("The company's `co` goes back to the version before {merge}."),
        };
        let passed: String = trials
            .trial
            .iter()
            .map(|command| format!("- `{}`: passed.\n", command.join(" ")))
            .collect();
        format!(
            "{why}\n\n**Changes**\n- `{PIN}` names {}/commit/{} in place of `{}`; `{LOCKED}` goes with it.\n\n\
             **Verified**\n- The commit is on `main` of its repository, and its checks passed there.\n- The program reads \
             the settings of this request.\n{passed}\n**Not verified**\n- The program on the live store: `co version` \
             looks at it once it serves.\n",
            self.commit.url(),
            self.commit.rev,
            self.named.rev,
        )
    }
}
