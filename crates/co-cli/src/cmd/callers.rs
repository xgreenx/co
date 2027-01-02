//! `co callers`: who calls what a change changes, up to the commands, hooks, duties, routes and files that reach it.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    env,
    fmt::{
        self,
        Write as _,
    },
    fs,
    io::{
        self,
        Write as _,
    },
    path::{
        Path,
        PathBuf,
    },
    process::{
        self,
        ExitCode,
    },
    sync::mpsc,
    thread,
    time::Duration,
};

use clap::{
    Args,
    Subcommand,
};
use co_callers::{
    Answer,
    Asked,
    Bounds,
    Build as Compiling,
    Caller,
    Changed,
    Compiler,
    Feature,
    Files,
    Found,
    Index,
    Lent,
    Limits,
    NoPart,
    Opened,
    Reaches,
    ReadBy,
    Readers,
    ScriptPrograms,
    Shelf,
    Source,
    Started,
    Step,
    Trace,
    Way,
    Whose,
};
use co_core::{
    Ancestry,
    Build,
    Command as Run,
    CommandRunner as _,
    Done,
    Env,
    Fork,
    GitDir,
    Globs,
    Home,
    ORIGIN_HEAD,
    PullRequestRef,
    Refusal,
    Repo,
    RunError,
    Sha,
    ShortSha as _,
    SteadyGit,
    System,
    company::places,
};
use co_github::{
    AS_GITHUB_DIFFS,
    LineCounts,
    PullRequest,
};
use co_messages::queue::QueueCheck;
use co_review::{
    answers::Callers,
    change::Checkout,
};
use jiff::SignedDuration;

use crate::{
    Checked,
    Command,
    Company,
    Context,
    cmd::daemon::compiler::{
        BEFORE,
        Carried,
        beside::{
            Beside,
            Came,
        },
    },
};

mod answers;
pub(crate) mod followed;
mod lints;
mod tests;
mod traces;
mod unsorted;
mod uses;

use answers::Answers;
use followed::{
    Answered,
    Change,
    Needs,
};
use lints::LintsArgs;
use tests::TestsArgs;
pub(crate) use traces::TracesArgs;
use unsorted::UnsortedArgs;
use uses::{
    Neighbours,
    UsesArgs,
};

/// How long git may take to name a commit.
pub(crate) const GIT: Duration = Duration::from_secs(10);

/// `co callers`.
#[derive(Debug, Subcommand)]
pub enum CallersArgs {
    /// Print where a person or a program comes in to what a change changes, each with its shortest way there.
    Of(OfArgs),
    /// Print every trace between what a change changes and the entry points, how many there are first.
    Traces(TracesArgs),
    /// Print each name that a change takes away or alters and that scripts, workflows or texts use, here and in the project's
    /// other repositories: a command, an option, a field or a word that is read.
    Uses(UsesArgs),
    /// Print what the lints find in what a change adds, by its text and by its compiler.
    Lints(LintsArgs),
    /// Print the tests that a change can affect, how many of how many first, and why where that is all of them. What a test
    /// has another machine or a container run is not known.
    Tests(TestsArgs),
    /// Print the files that a repository's main branch reaches from the entry points of a list and that nobody sorted: no rule
    /// of routing.toml gives them one of the importances named, and no list carries them. Only files in a folder `src` are
    /// told, at the root of the repository or below it.
    Unsorted(UnsortedArgs),
    /// Keep the index of a commit, made from what an indexer such as rust-analyzer wrote of it, for this session alone: it
    /// answers where the daemon has none.
    Keep(KeepArgs),
    /// Read the code of a commit of the repository in this folder, by its compiler where it has one, and write the index of
    /// who calls whom: the daemon starts it.
    #[command(hide = true)]
    Make(MakeArgs),
}

/// `co callers of [<head or link>] [--since <base>] [--most <n>]`
#[derive(Debug, Args)]
pub struct OfArgs {
    /// The change's last commit, or the link of a pull request, which is read in any folder.
    #[arg(default_value = "HEAD")]
    of: Change,
    /// The commit it starts from, in place of where it left origin's main, or the base of the request.
    #[arg(long)]
    since: Option<String>,
    /// Tell each changed name with all its callers, in place of each entry point with its traces.
    #[arg(long)]
    names: bool,
    /// Tell this changed name alone so, once for each of several.
    #[arg(long, value_name = "NAME")]
    name: Vec<String>,
    /// Trace this changed name alone, whose rule got stricter or whose answer changed; once for each of several.
    #[arg(long, value_name = "NAME")]
    stricter: Vec<String>,
    /// How many entry points are told, or with `--names` or `--name` how many ways of each name.
    #[arg(long, default_value_t = 10)]
    most: usize,
}

/// `co callers keep <scip> <commit>`
#[derive(Debug, Args)]
pub struct KeepArgs {
    /// The indexer's file, in the form SCIP.
    scip: PathBuf,
    /// The commit it was made of.
    commit: Sha,
}

/// `co callers make <folder> <commit> <came>`
#[derive(Debug, Args)]
pub struct MakeArgs {
    /// The folder that keeps the build for the next commit, and holds nothing else.
    folder: PathBuf,
    /// The commit.
    commit: Sha,
    /// The file that tells at the end what came of it, with the index beside it. No build may write there.
    came: PathBuf,
    /// Other people wrote the commit: nothing that its build says is told in their words, and their names are cut.
    #[arg(long)]
    others: bool,
    /// Whoever starts it put a fence around it already, so it puts none around the build: on Linux, which has none of its own
    /// here, no code compiles without this word.
    #[arg(long, conflicts_with = "others")]
    in_a_fence: bool,
    /// The repository and the commit that another machine knows these files by, as `<owner>/<name>@<commit>`: what came of
    /// them is written as an answer to that machine, and nothing is written where another try may give more.
    #[arg(long, value_name = "REPOSITORY@COMMIT", conflicts_with = "others")]
    answers: Option<Answers>,
    /// A folder whose programs it starts, by its path without links, and its place in the home folder on a second line.
    #[arg(long)]
    starts: Vec<Started>,
    /// A folder that it reads, by its path without links, after the variable that names it and a `=`.
    #[arg(long)]
    reads: Vec<Lent>,
    /// The folder of the compiler that reads the code, by its path without links; without it rustup says where that lies.
    #[arg(long)]
    toolchain: Option<PathBuf>,
    /// A feature that is on beside those that cargo has on by itself: its name, or `<package>/<name>`.
    #[arg(long)]
    feature: Vec<Feature>,
    /// Whether it leaves the code of its functions too, in the folder `flows` below that of the build.
    #[arg(long)]
    functions: bool,
    /// How long one language's part of the code may take, such as `30m`.
    #[arg(long, value_parser = part, default_value = "30m")]
    part: Duration,
    /// How many MB the facts of its crates may take together.
    #[arg(long, default_value_t = Limits::USUAL.facts_mb)]
    facts_mb: u64,
    /// How long it may take, in seconds; without it as long as three parts.
    #[arg(long)]
    longest: Option<u64>,
}

/// Follows the change of a pull request in the clone that the caller stands in, by the daemon's indexes alone: what a
/// reviewer is asked by is no index that a member made.
#[derive(Debug)]
pub struct InClone {
    here: Here,
    shelf: Shelf,
    /// The daemon's folder.
    state: PathBuf,
    build: Build,
    /// The request's base; without one the change starts where it left origin's main.
    base: Option<Sha>,
}

impl InClone {
    /// The working folder's clone; none where that is no clone of a repository.
    pub fn now(company: &Company<'_>) -> Option<InClone> {
        InClone::at(company, &env::current_dir().ok()?)
    }

    /// The clone that holds `folder`; none where it is in no clone of a repository.
    pub fn at(company: &Company<'_>, folder: &Path) -> Option<InClone> {
        let here = Here::of(folder, &company.records_home().ok()?).ok()?;
        InClone::of(company, &here.repo, &here.clone)
    }

    /// `folder`, which holds commits of `repo`; none without the daemon's folder.
    pub fn of(company: &Company<'_>, repo: &Repo, folder: &Path) -> Option<InClone> {
        let state = company.state_dir().ok()?;
        Some(InClone {
            shelf: Shelf::of(&state, repo),
            here: Here {
                clone: folder.to_owned(),
                repo: repo.clone(),
            },
            state,
            build: company.build().clone(),
            base: None,
        })
    }

    /// It where `pull` is read, `checkout`, which holds the head and the base that the clone itself may lack.
    pub fn over(self, checkout: &Checkout, pull: &PullRequest) -> InClone {
        InClone {
            here: Here {
                clone: checkout.path().to_owned(),
                ..self.here
            },
            base: pull.base_sha.clone(),
            ..self
        }
    }

    /// The same for the change that starts at `since`, a commit that its head holds.
    pub fn since(self, since: Sha) -> InClone {
        InClone {
            base: Some(since),
            ..self
        }
    }

    /// Where the change that ends at `head` starts.
    fn start(&self, head: &Sha) -> Result<Sha, Refusal> {
        match &self.base {
            Some(base) => self.here.shared(base, head),
            None => self.here.base(head),
        }
    }

    fn follow(&self, number: u64, head: &Sha) -> Result<Answer, Refusal> {
        let asked = Asked {
            clone: &self.here.clone,
            base: self.start(head)?,
            head: head.clone(),
        };
        let shelf = self.shelf.clone().telling(number, head)?;
        Ok(shelf.reaches(&asked, &System::default())?)
    }
}

impl Callers for InClone {
    /// A change that git or the index can't follow is asked nothing about its callers, and the log says why.
    fn reaches(&self, pr: &PullRequestRef, head: &Sha) -> Option<Answer> {
        if pr.repo != self.here.repo {
            return None;
        }
        self.follow(pr.number, head)
            .inspect_err(|error| tracing::warn!(%pr, %error, "co callers: the change is not followed"))
            .ok()
    }

    /// Nothing is asked about the names of a change that git can't tell, and the log says why.
    fn uses(&self, pr: &PullRequestRef, head: &Sha, past: &Globs) -> Option<Found> {
        if pr.repo != self.here.repo {
            return None;
        }
        let used = self.start(head).and_then(|base| {
            let neighbours =
                Neighbours::of(self.state.clone(), &self.build, &self.here.repo)?;
            let shelf = self.shelf.clone().telling(pr.number, head)?;
            neighbours.uses((&shelf, None), &self.here.clone, (&base, head), past)
        });
        used.inspect_err(|error| tracing::warn!(%pr, %error, "co callers: who uses its names is not looked for"))
            .ok()
    }
}

/// The clone that the caller stands in.
#[derive(Debug)]
pub(crate) struct Here {
    pub(crate) clone: PathBuf,
    pub(crate) repo: Repo,
}

impl Here {
    fn now(company: &Company<'_>) -> Result<Here, Refusal> {
        let folder = env::current_dir()
            .map_err(|error| Refusal::new(format!("co callers: {error}")))?;
        Here::of(&folder, &company.records_home()?)
    }

    pub(crate) fn of(folder: &Path, home: &Home) -> Result<Here, Refusal> {
        let git = GitDir::of(folder).ok_or_else(|| {
            Refusal::new(format!(
                "co callers: {} is in no clone of a repository: run it in one, or name a pull request by its link, which is \
                 read in any folder: `co callers of https://github.com/<owner>/<repository>/pull/<number>`",
                folder.display()
            ))
        })?;
        let repo = git.repository(places(), home);
        Ok(Here {
            clone: git.checkout().to_owned(),
            repo: repo.unwrap_or_else(|| git.own_name()),
        })
    }

    /// The indexes that this session made.
    pub(crate) fn own(&self, ctx: &Context<'_>) -> Result<Shelf, Refusal> {
        let session = &ctx.company.session()?.id;
        Ok(Shelf::of(&ctx.company.members_dir()?.join(session), &self.repo).by_hand())
    }

    /// Where the change that ends at `head` left origin's default branch, as the clone was told of it.
    pub(crate) fn base(&self, head: &Sha) -> Result<Sha, Refusal> {
        let told = self.commit(&["rev-parse", "--verify", "--quiet", ORIGIN_HEAD])?;
        let main = told.ok_or_else(|| {
            Refusal::new(format!(
                "co callers: {} does not know origin's default branch, where the change would start: name the commit it starts \
                 from with `--since <commit>`. Where it has an origin, `git remote set-head origin -a` asks for the branch's \
                 name and `git fetch origin` brings it",
                self.clone.display()
            ))
        })?;
        self.shared(&main, head)
    }

    /// Each commit of `head` that `base` lacks.
    pub(crate) fn since(&self, base: &Sha, head: &Sha) -> Result<BTreeSet<Sha>, Refusal> {
        let range = format!("{base}..{head}");
        let listed = self.ran(&["rev-list", &range]).and_then(Done::checked);
        let listed = listed.map_err(Refusal::of)?.stdout;
        let listed = String::from_utf8_lossy(&listed);
        listed
            .lines()
            .map(|commit| commit.parse().map_err(Refusal::of))
            .collect()
    }

    /// The last commit that `main` and `head` share.
    fn shared(&self, main: &Sha, head: &Sha) -> Result<Sha, Refusal> {
        match self.fork(main.as_str(), head.as_str())? {
            Fork::At(base) => base.parse().map_err(Refusal::of),
            Fork::Apart | Fork::NotHere => Err(Refusal::new(format!(
                "co callers: {} finds no commit that {} and {} share: name the one that the change starts from with \
                     `--since <commit>`",
                self.clone.display(),
                main.short_sha(),
                head.short_sha()
            ))),
        }
    }

    /// The commit before the one that `pull` merged as, `landed`. Refused where that one is no merge and changes fewer files
    /// than the request, or other lines: its other commits may stand on the branch below it, or what it lacks came there
    /// another way.
    fn before_merge(&self, pull: &PullRequest, landed: &Sha) -> Result<Sha, Refusal> {
        let before = self.named(&format!("{landed}^"))?;
        let second = format!("{landed}^2");
        if self
            .commit(&["rev-parse", "--verify", "--quiet", &second])?
            .is_some()
        {
            return Ok(before);
        }
        let list = ["--no-replace-objects", "diff-tree", "-r", "--numstat"];
        let ends = [before.as_str(), landed.as_str()];
        let list = [&list[..], &AS_GITHUB_DIFFS, &ends].concat();
        let changed = self.ran(&list)?.checked()?.stdout;
        let changed = String::from_utf8_lossy(&changed);
        // A line a file: how many lines it adds, how many it removes and its name, with `-` for each number of a binary file.
        let sum = |column: usize| -> u64 {
            let numbers = changed
                .lines()
                .filter_map(|line| line.split('\t').nth(column));
            numbers
                .filter_map(|number| number.parse::<u64>().ok())
                .sum()
        };
        let (added, removed) = (sum(0), sum(1));
        let files = changed.lines().count();
        let lines = LineCounts { added, removed };
        let is_short = u64::try_from(files).is_ok_and(|files| files < pull.changed_count);
        if !is_short && pull.lines.is_none_or(|whole| whole == lines) {
            return Ok(before);
        }
        let of = pull.lines.map(|whole| format!(" ({lines} of its {whole})"));
        Err(Refusal::new(format!(
            "co callers: {} merged as {}, which changes {files} of its {} files{}; its other commits may stand below that \
             one. `--since {before}` reads that commit alone, and `--since` with the one before its first reads them all",
            pull.reference,
            landed.short_sha(),
            pull.changed_count,
            of.unwrap_or_default(),
        )))
    }

    /// The commit that `name` stands for here.
    fn named(&self, name: &str) -> Result<Sha, Refusal> {
        let commit = format!("{name}^{{commit}}");
        self.commit(&[
            "rev-parse",
            "--verify",
            "--quiet",
            "--end-of-options",
            &commit,
        ])?
        .ok_or_else(|| {
            let request = match self.repo.is_on_github() {
                true => format!(
                    ", and a pull request is read by its link: `co callers of https://github.com/{}/pull/<number>`",
                    self.repo
                ),
                false => String::new(),
            };
            Refusal::new(format!(
                "co callers: {} has no commit `{name}`: `git fetch origin` brings what was pushed to a branch{request}",
                self.clone.display()
            ))
        })
    }

    /// The commit that git answers `args` with; none where it finds none.
    pub(crate) fn commit(&self, args: &[&str]) -> Result<Option<Sha>, Refusal> {
        let done = self.ran(args)?;
        if !done.succeeded() {
            tracing::debug!(
                stderr = %String::from_utf8_lossy(&done.stderr),
                "co callers: git finds no commit"
            );
            return Ok(None);
        }
        String::from_utf8_lossy(&done.stdout)
            .trim()
            .parse()
            .map(Some)
            .map_err(|error| {
                Refusal::new(format!("co callers: git {}: {error}", args.join(" ")))
            })
    }
}

impl Ancestry for Here {
    fn ran(&self, args: &[&str]) -> Result<Done, RunError> {
        SteadyGit::default().run(&Run::git(args, GIT).cwd(&self.clone))
    }
}

impl OfArgs {
    fn text(&self, ctx: &Context<'_>) -> Result<String, Refusal> {
        let followed = self.of.followed(self.since.as_deref(), ctx)?;
        let reaches = followed.told(Needs::Calls, ctx, |shelf| {
            Ok(
                match shelf.reaches(&followed.asked(), &System::default())? {
                    Answer::Reaches(reaches) => Some(reaches),
                    Answer::NoIndex { .. } => None,
                },
            )
        })?;
        let reaches = match reaches {
            Answered::Now(reaches) => reaches,
            Answered::Waits(waits) => {
                let again = format!("co callers of {}", self.of);
                return Err(followed.no_index(&waits, &again)?);
            }
        };
        Named {
            names: self
                .name
                .iter()
                .chain(&self.stricter)
                .map(String::as_str)
                .collect(),
            of: &self.of,
            since: self.since.as_deref(),
        }
        .among(&followed.head, || {
            reaches.changed.iter().map(|changed| changed.name.as_str())
        })?;
        Ok(Told {
            reaches: &reaches,
            names: self.names || !self.name.is_empty(),
            only: &self.name,
            stricter: &self.stricter,
            most: self.most,
        }
        .to_string())
    }
}

/// The names that a reader asks about, one by one, of the change `of` from `since` on.
struct Named<'a> {
    names: Vec<&'a str>,
    of: &'a Change,
    since: Option<&'a str>,
}

impl Named<'_> {
    /// Refused with each name that is none of those that the change to `head` has `changed`, and the ones that end with it.
    fn among<'c, C: Iterator<Item = &'c str>>(
        &self,
        head: &Sha,
        changed: impl Fn() -> C,
    ) -> Result<(), Refusal> {
        let missing = self
            .names
            .iter()
            .filter(|name| !changed().any(|one| one == **name));
        let why = missing.map(|name| {
            let like: BTreeSet<&str> =
                changed().filter(|one| one.ends_with(name)).collect();
            let like: Vec<String> = like.iter().map(|one| format!("`{one}`")).collect();
            let head = head.short_sha();
            match &like[..] {
                [] => format!("the change to {head} touches no `{name}`"),
                like => format!(
                    "the change to {head} touches no `{name}`, but {}: give the name in full",
                    like.join(", ")
                ),
            }
        });
        let why: Vec<String> = why.collect();
        if why.is_empty() {
            return Ok(());
        }
        let since = self.since.map(|since| format!(" --since {since}"));
        Err(Refusal::new(format!(
            "co callers: {}. `co callers of {}{} --names` prints each name that it touches",
            why.join("; "),
            self.of,
            since.unwrap_or_default()
        )))
    }
}

impl KeepArgs {
    fn keep(&self, ctx: &Context<'_>) -> Result<String, Refusal> {
        let here = Here::now(&ctx.company)?;
        let scip = fs::read(&self.scip).map_err(|error| {
            Refusal::new(format!("co callers: {}: {error}", self.scip.display()))
        })?;
        let index =
            Index::of(&here.clone, self.commit.clone(), &scip, &System::default())?;
        let own = here.own(ctx)?;
        own.keep(&index, None)?;
        own.keep_only(&[self.commit.clone()].into(), &BTreeMap::new())?;
        Ok(format!(
            "The index of {} is kept for you alone.\n",
            self.commit.short_sha()
        ))
    }
}

/// The time that `text` tells, such as `30m`.
fn part(text: &str) -> Result<Duration, jiff::Error> {
    let told: SignedDuration = text.parse()?;
    Duration::try_from(told)
}

impl MakeArgs {
    /// Writes what came of it: the index, or why there is none, which may pass where this machine lacks the network or the
    /// program that would read the code. A build that was stopped writes nothing.
    pub(crate) fn run(&self) -> ExitCode {
        let Err(why) = self.made() else {
            return ExitCode::SUCCESS;
        };
        // An answer is kept for its commit, so a failure is none.
        if self.answers.is_none()
            && let Err(error) = Came::Failed(why.to_string()).write(&self.came, None)
        {
            tracing::warn!(%error, "why a build failed is not written");
        }
        // Standard error may be closed; the exit code still says that it failed.
        writeln!(io::stderr(), "co: {why}").ok();
        ExitCode::FAILURE
    }

    fn made(&self) -> Result<(), Refusal> {
        let refused = |path: &Path| {
            let path = path.display().to_string();
            move |error| Refusal::new(format!("co callers: {path}: {error}"))
        };
        self.ends_in_time().map_err(refused(&self.folder))?;
        let program = match env::var_os(BEFORE) {
            Some(before) => before.into(),
            None => env::current_exe().map_err(refused(Path::new("this program")))?,
        };
        let laid = tempfile::tempdir().map_err(refused(&env::temp_dir()))?;
        let beside = laid.path().canonicalize().map_err(refused(laid.path()))?;
        let clippy = Carried::OURS.serves(&Env::current(), &program, &beside)?;
        let limits = self.limits();
        let bounds = Bounds {
            time: limits.part,
            ..Bounds::default()
        };
        let read_by = ReadBy {
            features: self.feature.iter().cloned().collect(),
            limits,
            functions: self.functions,
            target: None,
        };
        let no_home = || refused(Path::new("the home folder"));
        let of_env = Home::of_env().map_err(no_home())?;
        let build = Compiling {
            read_by: &read_by,
            clone: Path::new("."),
            folder: &self.folder.canonicalize().map_err(refused(&self.folder))?,
            program: &program,
            clippy: &clippy,
            compiler: Compiler::SERVES,
            toolchain: self.toolchain.as_deref(),
            typescript: &ScriptPrograms::place(of_env.path()),
            whose: match (self.others, self.in_a_fence) {
                (true, _) => Whose::Others(bounds),
                (false, true) => Whose::Within(bounds),
                (false, false) => Whose::Fenced(bounds),
            },
            opened: Opened {
                starts: &self.starts,
                reads: &self.reads,
            },
        };
        let home = Home::of_user().map_err(no_home())?;
        let readers = Readers::of(build, home.path());
        let index = readers.index(&self.commit, &System::default());
        // Out of the folder that the next build empties.
        let index = index.map(|mut index| {
            index.lay_at(&Beside::of(&self.came).code());
            index
        });
        if let Some(answers) = &self.answers {
            let read = Files {
                clone: Path::new("."),
                commit: &self.commit,
                runner: &System::default(),
            };
            return answers.write(index, &read_by, read.root()?, &self.came);
        }
        let index = match index {
            Ok(index) => index,
            Err(why) => {
                let came = match why {
                    NoPart::InCommit(why) | NoPart::Ignored(why) => Came::Never(why),
                    NoPart::NotInstalled { why, .. } | NoPart::NoNetwork(why) => {
                        Came::NotNow(why)
                    }
                    why @ NoPart::ForNow(_) => return Err(why.into()),
                };
                return came.write(&self.came, None).map_err(refused(&self.came));
            }
        };
        let index = index
            .written()
            .map_err(|error| Refusal::new(format!("co callers: the index: {error}")))?;
        let came = Came::Index.write(&self.came, Some(&index));
        came.map_err(refused(&self.came))?;
        drop(laid);
        Ok(())
    }

    fn limits(&self) -> Limits {
        Limits {
            part: self.part,
            facts_mb: self.facts_mb,
        }
    }

    /// Has this program end once it took too long, whoever waits for it. What it left running in the sandbox is ended before
    /// the next build there.
    fn ends_in_time(&self) -> io::Result<()> {
        let longest = self.longest.map(Duration::from_secs);
        let longest = longest.unwrap_or_else(|| self.limits().whole());
        let wait = move || {
            let (never, ended) = mpsc::channel::<()>();
            ended.recv_timeout(longest).ok();
            drop(never);
            tracing::error!(?longest, "the build of an index took too long");
            process::exit(1);
        };
        let named = thread::Builder::new().name("co build's end".to_owned());
        named.spawn(wait).map(drop)
    }
}

impl Command for CallersArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Read
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        _checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let text = match self {
            CallersArgs::Of(of) => of.text(ctx)?,
            CallersArgs::Traces(traces) => {
                return traces.tell(ctx).map(|()| ExitCode::SUCCESS)
            }
            CallersArgs::Uses(uses) => uses.text(ctx)?,
            CallersArgs::Lints(lints) => lints.text(ctx)?,
            CallersArgs::Tests(tests) => tests.text(ctx)?,
            CallersArgs::Unsorted(unsorted) => unsorted.text(ctx)?,
            CallersArgs::Keep(keep) => keep.keep(ctx)?,
            CallersArgs::Make(make) => return Ok(make.run()),
        };
        ctx.out
            .write_all(text.as_bytes())
            .map_err(|error| Refusal::new(format!("co callers: {error}")))?;
        Ok(ExitCode::SUCCESS)
    }
}

/// What a change reaches, as a reader sees it.
struct Told<'r> {
    reaches: &'r Reaches,
    names: bool,
    only: &'r [String],
    stricter: &'r [String],
    most: usize,
}

impl fmt::Display for Told<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.reaches.changed.is_empty() {
            return f.write_str(
                "It changes no function, no constant and no type outside tests.\n",
            );
        }
        if self.names {
            let told = |changed: &&Changed| {
                self.only.is_empty() || self.only.contains(&changed.name)
            };
            for changed in self.reaches.changed.iter().filter(told) {
                writeln!(f, "{}, {}", changed.name, changed.at)?;
                self.callers(changed, f)?;
                self.ways(changed, f)?;
            }
        } else {
            self.entries(f)?;
        }
        By {
            index: &self.reaches.index,
            source: self.reaches.source,
            gaps: &self.reaches.gaps,
        }
        .fmt(f)
    }
}

/// What an answer rests on.
struct By<'i> {
    /// The commit whose index served.
    index: &'i Sha,
    source: Source,
    /// What is missing from it, a sentence each.
    gaps: &'i [String],
}

impl fmt::Display for By<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let index = match self.source {
            Source::Run => self.index.short_sha().to_string(),
            Source::Member => {
                format!("{} that a member made by hand", self.index.short_sha())
            }
        };
        writeln!(f, "By the index of {index}.")?;
        self.gaps.iter().try_for_each(|gap| writeln!(f, "{gap}"))
    }
}

impl Told<'_> {
    /// Each entry point with its traces down to what changed, their shared beginnings once.
    fn entries(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let entries = self.reaches.entries(self.stricter);
        for one in entries.of.iter().take(self.most) {
            writeln!(f, "{} `{}`", one.entry.kind, one.entry.name)?;
            let mut before: Vec<&Step> = Vec::new();
            for Trace { to, way } in &one.traces {
                let steps: Vec<&Step> = way.through.iter().rev().collect();
                let shared = before
                    .iter()
                    .zip(&steps)
                    .take_while(|(one, other)| one == other)
                    .count();
                for (depth, step) in steps.iter().enumerate().skip(shared) {
                    let unsure = if step.unsure { ", unsure" } else { "" };
                    writeln!(
                        f,
                        "{}{}, {}{unsure}",
                        "  ".repeat(depth + 1),
                        step.name,
                        step.at
                    )?;
                }
                let what = if to.new { "new" } else { "changed" };
                let indent = "  ".repeat(steps.len() + 1);
                writeln!(f, "{indent}= {what}: {}, {}", to.name, to.at)?;
                before = steps;
            }
            if one.traces.iter().any(|trace| !trace.way.tested) {
                writeln!(f, "  no test starts there")?;
            }
            if one.others > 0 {
                writeln!(f, "  it reaches {} more changed names", one.others)?;
            }
        }
        for (changed, count) in &entries.wide {
            writeln!(
                f,
                "{} is reached from {count} entry points: `--name {}` tells them.",
                changed.name, changed.name
            )?;
        }
        let left = entries.of.len().saturating_sub(self.most) + entries.elsewhere;
        if left > 0 {
            writeln!(f, "{left} more entry points.")?;
        }
        let unreached = self
            .reaches
            .changed
            .iter()
            .filter(|changed| changed.ways.is_empty());
        let (off, unreached): (Vec<&Changed>, Vec<&Changed>) =
            unreached.partition(|changed| changed.off);
        for (what, changed) in [
            ("No entry point known for", unreached),
            (
                "Not compiled where the index was made, so their callers are not known,",
                off,
            ),
        ] {
            let names: Vec<&str> = changed
                .iter()
                .map(|changed| changed.name.as_str())
                .collect();
            if !names.is_empty() {
                writeln!(f, "{what} {}: {}.", names.len(), names.join(", "))?;
            }
        }
        Ok(())
    }

    /// Everything that names `changed`, with where that leads.
    fn callers(&self, changed: &Changed, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (changed.callers.len(), changed.above) {
            (0, _) => return Ok(()),
            (1, above) => writeln!(f, "  one caller, {above} above in all:")?,
            (callers, above) => {
                writeln!(f, "  {callers} callers, {above} above in all:")?
            }
        }
        for Caller { step, way } in &changed.callers {
            let unsure = if step.unsure { ", unsure" } else { "" };
            let leads = way
                .as_ref()
                .map_or("no entry point known".to_owned(), |way| {
                    format!("{} `{}`", way.entry.kind, way.entry.name)
                });
            writeln!(f, "  - {}, {}{unsure}: {leads}", step.name, step.at)?;
        }
        if !changed.ways.is_empty() {
            writeln!(f, "  the shortest way from each entry point:")?;
        }
        Ok(())
    }

    /// The ways of `changed` as a tree: what two of them share stands once.
    fn ways(&self, changed: &Changed, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if changed.ways.is_empty() && changed.off {
            return writeln!(
                f,
                "  not compiled where the index was made, so its callers are not known"
            );
        }
        if changed.ways.is_empty() {
            let what = if changed.callers.is_empty() {
                "caller"
            } else {
                "entry point"
            };
            return writeln!(f, "  no {what} known");
        }
        let mut shown: Vec<&Way> = changed.ways.iter().take(self.most).collect();
        // Ways that share their beginning stand together, in the order of the shortest of them.
        let place = |way: &Way| -> Vec<usize> {
            (1..=way.through.len())
                .filter_map(|length| {
                    let begins = way.through.get(..length)?;
                    changed
                        .ways
                        .iter()
                        .position(|other| other.through.starts_with(begins))
                })
                .collect()
        };
        shown.sort_by_key(|way| place(way));
        let mut before: &[Step] = &[];
        for way in shown {
            let shared = before
                .iter()
                .zip(&way.through)
                .take_while(|(one, other)| one == other)
                .count();
            for (depth, step) in way.through.iter().enumerate().skip(shared) {
                let unsure = if step.unsure { ", unsure" } else { "" };
                writeln!(
                    f,
                    "{}{}, {}{unsure}",
                    "  ".repeat(depth + 1),
                    step.name,
                    step.at
                )?;
            }
            let mut entry = "  ".repeat(way.through.len() + 1);
            write!(entry, "= {} `{}`", way.entry.kind, way.entry.name)?;
            if !way.tested {
                entry += ", no test starts there";
            }
            writeln!(f, "{entry}")?;
            before = &way.through;
        }
        match changed.ways.len().saturating_sub(self.most) {
            0 => Ok(()),
            more => writeln!(f, "  and {more} longer ways"),
        }
    }
}
