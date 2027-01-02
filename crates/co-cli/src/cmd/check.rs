//! `co check`: what must hold in the code, written as a check in the language of `co-intents` and asked of each place by the
//! facts that the builds left of a commit.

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
    io::{
        self,
        IsTerminal as _,
        Read as _,
        Write as _,
    },
    path::Path,
    process::ExitCode,
    time::{
        Duration,
        Instant,
    },
};

use clap::Args;
use co_callers::{
    Change,
    CodeShelves,
    CommitCode,
    Hunk,
    RustItems,
    Shelf,
    ShelfError,
    Why as NoIndexWhy,
};
use co_core::{
    Ancestry,
    ConfigError,
    Done,
    Fork,
    Refusal,
    Repo,
    RunError,
    Sha,
    ShortSha as _,
    SteadyGit,
    WrittenOut,
    daemon,
};
use co_intents::{
    Answer,
    Came,
    Check,
    CrateFacts,
    Groups,
    Outcome,
    Program,
    Replaced,
    Shown,
    Touched,
    TouchedFile,
    Unseen,
    WORDS,
    Why,
};
use co_messages::queue::QueueCheck;
use co_review::reading::Printed;
use co_run::{
    Files,
    LentRepo,
};
use co_watch::{
    checkcounts::{
        CheckRoute,
        Ended,
        Places,
        Ran,
    },
    lints::OUTSIDE,
    pointed::{
        Pointed,
        Pointing,
    },
};

use crate::{
    Checked,
    Command,
    Company,
    Context,
    cmd::{
        callers::{
            GIT,
            Here,
            followed::Waits,
        },
        code::{
            At,
            Indexed,
        },
        msg::Print as _,
    },
};

/// The most bytes that the checks of one call take.
const MOST: u64 = 4 * 1024;
/// How many lines stand before and behind a place at which a check does not hold.
const AROUND: u32 = 2;
/// The most bytes that the lines of a change take.
const MOST_LINES: u64 = 64 * 1024 * 1024;
/// How long the daemon has to write down how the checks ended.
const TOLD: Duration = Duration::from_secs(2);

/// `co check`
#[derive(Debug, Args)]
#[command(after_help = "\
It reads checks on standard input, and `co check --words` prints their language with an example of each question:

  co check <<'END'
  check a file that was not deleted is told
  find  call of fs::remove_file
  must  not result lost
  END

Steps that several checks name have one name in `intents/<owner>/<name>/groups.txt` of the company's build folder.

It answers on the folder as it stands, with what is not committed or not pushed. Where Rust files changed since the last \
facts, the daemon builds the folder first, and the call waits up to 100 seconds: ask once a piece of work stands, not at each \
line. Where that build is not done by then, the last facts answer, and each changed file is named as not read.

With `--since <commit>` a line `where changed` keeps to the functions that the change touched, and the code says how the \
places end that differ. A check without `must` lists its places. It ends with 0 where all hold, or such a list has a place; with 1 where one does not hold; with 2 where a check does not run; and with 3 where none fails and \
something is not known, nothing is meant, or code that serves was not read.")]
pub struct CheckArgs {
    /// Ask about this commit, branch or tag of the clone, or of another repository as `<owner>/<name>@<commit or branch>`. One
    /// without facts is built first.
    #[arg(long, value_name = "commit")]
    at: Option<At>,
    /// Show what the change since this commit did, named as for `--at`: the places that are new, gone or answer otherwise. It starts
    /// where the two parted, and its head is the last commit of the folder unless `--at` names one.
    #[arg(long, value_name = "commit")]
    since: Option<At>,
    /// List also the places at which a check holds.
    #[arg(long)]
    yes: bool,
    /// List all places that are not known, in the place of the first ones.
    #[arg(long)]
    open: bool,
    /// List all code that serves and was not read, and why, with the count of that for tests.
    #[arg(long)]
    not_read: bool,
    /// Print the language: what can be asked, with an example of each, and its words.
    #[arg(long, exclusive = true)]
    words: bool,
}

/// What the checks are about, and the facts that answer them.
struct Subject {
    code: Indexed,
    /// The commit that it is, or the last one of the folder.
    head: Sha,
    /// The commit whose facts answer.
    read_at: Sha,
    facts: CommitCode,
    read: Read,
    /// The Rust files that read otherwise than there.
    differ: Vec<Differs>,
    /// Where the change starts that is asked about.
    start: Option<Start>,
}

/// Which code the facts of a folder tell of.
enum Read {
    /// The folder as it stands.
    Folder,
    /// The nearest commit that has some; and why its own change has none, where it has one.
    Nearest(Option<String>),
}

/// Facts, the commit whose they are, and which code of the folder that is.
type Found = (Sha, CommitCode, Read);

/// Why there are no facts of some code.
enum NoFacts {
    /// No build of this repository writes them.
    NotAsked(Repo),
    /// Its build is not done.
    Waits(Waits),
    /// A stranger wrote it.
    Outside,
    /// Its build ended without them.
    Left(NoIndexWhy),
}

/// Where a change starts, and what it did from there on.
struct Start {
    at: Sha,
    facts: CommitCode,
    touched: Touched,
}

/// A repository that borrows, as one that tells where its commits part.
struct Lends<'l, 'a>(&'l LentRepo<'a>);

impl Ancestry for Lends<'_, '_> {
    fn ran(&self, args: &[&str]) -> Result<Done, RunError> {
        self.0.git(args)
    }
}

/// A file that reads otherwise than where the facts were made.
struct Differs {
    file: String,
    /// Whether it was not there.
    is_new: bool,
}

/// What a call came to.
struct Told {
    /// What it prints, or why that is too much.
    text: Result<String, Refusal>,
    codes: Vec<u8>,
    ran: Vec<Ran>,
}

/// Text that strangers wrote, with each sign written out that a reader does not see or that moves what a terminal shows.
trait Shows {
    fn shown(&self) -> String;
    /// The same of a name or a reason, which takes one line of an answer.
    fn in_line(&self) -> String;
}

impl Shows for str {
    fn shown(&self) -> String {
        WrittenOut(self).to_string()
    }

    fn in_line(&self) -> String {
        self.shown().replace('\n', "⟨U+000A⟩")
    }
}

impl Command for CheckArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Read
    }

    /// A refusal ends as a check that does not run: the code of other commands' refusals says here that one does not hold.
    fn run(
        self,
        ctx: &mut Context<'_>,
        _checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let code = self.answer(ctx).unwrap_or_else(|refusal| {
            // Standard error may be closed; the exit code still tells the end.
            writeln!(io::stderr(), "co: {}", refusal.to_string().shown()).ok();
            Outcome::NOT_ASKED
        });
        Ok(ExitCode::from(code))
    }
}

impl CheckArgs {
    fn answer(&self, ctx: &mut Context<'_>) -> Result<u8, Refusal> {
        if self.words {
            ctx.out.print(WORDS)?;
            return Ok(Outcome::Yes.code());
        }
        let text = CheckArgs::input()?;
        let groups = match self.repo(&ctx.company) {
            Some(repo) => ctx.company.groups(&repo)?,
            None => Groups::default(),
        };
        let checks = match Check::read_with(&text, &groups) {
            Ok(checks) => checks,
            Err(misread) => {
                ctx.company
                    .count(self.without_answer(&ctx.company, Ended::Refused));
                return Err(CheckArgs::refused(format!(
                    "{misread}. `co check --words` prints the language"
                )));
            }
        };
        if checks.is_empty() {
            return Err(CheckArgs::refused(
                "standard input holds no check: `co check --words` prints the language with examples",
            ));
        }
        let subject = match self.subject(ctx)? {
            Ok(subject) => subject,
            Err(why) => {
                ctx.company
                    .count(self.without_answer(&ctx.company, Ended::NoFacts));
                return Err(why);
            }
        };
        let printed = Printed::of(ctx.company.env());
        let Told { text, codes, ran } = subject.told(&checks, self, printed)?;
        let printed = text.map(|text| ctx.out.print(text));
        ctx.company.count(ran);
        printed??;
        Ok(Outcome::code_of_all(&codes))
    }

    fn refused(why: impl fmt::Display) -> Refusal {
        Refusal::new(format!("co check: {why}"))
    }

    fn input() -> Result<String, Refusal> {
        let input = io::stdin();
        if input.is_terminal() {
            return Err(CheckArgs::refused(
                "it reads checks on standard input: `co check --words` prints the language with examples",
            ));
        }
        let mut text = Vec::new();
        input
            .take(MOST + 1)
            .read_to_end(&mut text)
            .map_err(|error| CheckArgs::refused(format!("standard input: {error}")))?;
        if text.len() as u64 > MOST {
            return Err(CheckArgs::refused(format!(
                "the checks of one call take at most {MOST} bytes"
            )));
        }
        String::from_utf8(text)
            .map_err(|_| CheckArgs::refused("standard input holds no text"))
    }

    /// The repository that is asked about, where it is known.
    fn repo(&self, company: &Company<'_>) -> Option<Repo> {
        match &self.at {
            Some(At::Of(repo, _) | At::Begins(repo, _) | At::Newest(repo, _)) => {
                Some(repo.clone())
            }
            Some(At::Here(_)) | None => env::current_dir()
                .ok()
                .zip(company.records_home().ok())
                .and_then(|(folder, home)| Here::of(&folder, &home).ok())
                .map(|here| here.repo),
        }
    }

    /// The line of a call that gave no answer; none where its repository is not known.
    fn without_answer(&self, company: &Company<'_>, ended: Ended) -> Vec<Ran> {
        let ran = self.repo(company).map(|repo| Ran {
            repo,
            commit: None,
            took: Duration::ZERO,
            ended,
        });
        ran.into_iter().collect()
    }

    /// What is asked about, or why no facts tell of it.
    fn subject(&self, ctx: &Context<'_>) -> Result<Result<Subject, Refusal>, Refusal> {
        let company = &ctx.company;
        let folder = env::current_dir().map_err(CheckArgs::refused)?;
        let own = |here: &Here| here.own(ctx).ok();
        let last = At::Here("HEAD".to_owned());
        // A change lies between two commits, so the folder's own files have no part in it.
        let at = self.at.as_ref().or(self.since.as_ref().map(|_| &last));
        let code = match at {
            Some(at) => Indexed::asked(at, &folder, company, own)?,
            None => {
                let here = Indexed::at(&folder, None, company, own)?;
                here.ok_or_else(Indexed::no_commit)?
            }
        };
        let head = code.head().clone();
        let daemon = Shelf::of(&company.state_dir()?, code.repo());
        let here = Here {
            clone: code.folder().to_owned(),
            repo: code.repo().clone(),
        };
        let shelves = [Some(daemon.clone()), Some(daemon.pointed()), own(&here)];
        let shelves: Vec<Shelf> = shelves.into_iter().flatten().collect();
        let begins = match &self.since {
            Some(since) => {
                let since = Indexed::asked(since, &folder, company, own)?;
                Some(Start::of(&since, &code)?)
            }
            None => None,
        };
        let found = match (&begins, at) {
            (Some(begins), _) => {
                let ends = (code.repo(), [begins, &head]);
                company.facts_of_both(&shelves, ends, code.folder())?.map(
                    |[start, (read_at, facts)]| {
                        ((read_at, facts, Read::Nearest(None)), Some(start))
                    },
                )
            }
            (None, Some(_)) => company
                .facts_at(&shelves, (code.repo(), &head), code.folder())?
                .map(|(read_at, facts)| ((read_at, facts, Read::Nearest(None)), None))
                .map_err(|none| none.refusal(head.short_sha())),
            (None, None) => {
                let found = company.facts_here(&shelves, &code)?;
                found.map(|found| (found, None))
            }
        };
        let ((read_at, facts, read), before) = match found {
            Ok(found) => found,
            Err(why) => return Ok(Err(why)),
        };
        let start = match begins.zip(before) {
            Some((at, (start, before))) => Some(Start {
                touched: Touched::between(
                    (&start, &before),
                    (&read_at, &facts),
                    code.folder(),
                )?,
                at,
                facts: before,
            }),
            None => None,
        };
        let differ = match code.commit_read() {
            // Of a head that touches no code the facts are those of the commit that it starts from.
            Some(_) => Vec::new(),
            None => Differs::since(&read_at, code.folder())?,
        };
        Ok(Ok(Subject {
            code,
            head,
            read_at,
            facts,
            read,
            differ,
            start,
        }))
    }
}

impl fmt::Display for NoFacts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NoFacts::NotAsked(repo) => write!(
                f,
                "no build writes the facts of {repo}: the check itself is fine, and `functions` in the company's \
                 `compiles.toml` names the repositories that have them"
            ),
            NoFacts::Waits(waits) => waits.fmt(f),
            NoFacts::Outside => f.write_str(OUTSIDE),
            NoFacts::Left(why) => why.fmt(f),
        }
    }
}

impl NoFacts {
    /// Why a check of `code` does not run, and what to do next.
    fn refusal(&self, code: &str) -> Refusal {
        let next = match self {
            NoFacts::NotAsked(_) => return CheckArgs::refused(self),
            NoFacts::Waits(_) => ". The check itself is fine: ask it again then",
            NoFacts::Outside => {
                ". The check itself is fine: ask it of the commit that the change starts from, with `--at <that commit>`, and \
                 read the change by hand"
            }
            NoFacts::Left(_) => "",
        };
        CheckArgs::refused(format!("no facts of {code}: {self}{next}"))
    }
}

impl Company<'_> {
    /// The groups of steps that the company's `intents/<owner>/<name>/groups.txt` names for the code of `repo`; none without it.
    fn groups(&self, repo: &Repo) -> Result<Groups, Refusal> {
        let name = format!("intents/{repo}/groups.txt");
        match self.build().text(&name) {
            Ok(text) => Groups::read(&text)
                .map_err(|misread| CheckArgs::refused(format!("{name}: {misread}"))),
            Err(ConfigError::Read { source, .. })
                if source.kind() == io::ErrorKind::NotFound =>
            {
                Ok(Groups::default())
            }
            Err(error) => Err(CheckArgs::refused(error)),
        }
    }

    /// The facts of both `ends` of a change of `repo`, as [`Company::facts_at`] has those of one: compiled for one system wherever
    /// both are to be had for it, since code for another system is in none of them.
    fn facts_of_both(
        &self,
        shelves: &[Shelf],
        (repo, ends): (&Repo, [&Sha; 2]),
        folder: &Path,
    ) -> Result<Result<[(Sha, CommitCode); 2], Refusal>, Refusal> {
        let of_one_system = || -> Result<Option<[(Sha, CommitCode); 2]>, ShelfError> {
            let shelves = CodeShelves::of(shelves)?;
            let [base, head] = ends;
            let (base, head) = (shelves.coded_as(base)?, shelves.coded_as(head)?);
            let both = shelves.both([&base, &head])?;
            Ok(both.map(|[before, now]| [(base, before), (head, now)]))
        };
        if let Some(both) = of_one_system().map_err(Refusal::of)? {
            return Ok(Ok(both));
        }
        let [base, head] = ends;
        let now = match self.facts_at(shelves, (repo, head), folder)? {
            Ok(now) => now,
            Err(none) => return Ok(Err(none.refusal(head.short_sha()))),
        };
        let before = match self.facts_at(shelves, (repo, base), folder)? {
            Ok(before) => before,
            Err(none) => return Ok(Err(none.refusal(base.short_sha()))),
        };
        // A build that one end waited for may have brought the system of the other.
        if before.1.compiled_for != now.1.compiled_for
            && let Some(both) = of_one_system().map_err(Refusal::of)?
        {
            return Ok(Ok(both));
        }
        Ok(Ok([before, now]))
    }

    /// The facts of the folder of `code` as it stands: those of the nearest commit where no Rust file changed since, else those
    /// that the daemon builds of it now. Where that leaves none, the nearest ones, with the reason; or why there are none at all.
    fn facts_here(
        &self,
        shelves: &[Shelf],
        code: &Indexed,
    ) -> Result<Result<Found, Refusal>, Refusal> {
        let (folder, repo) = (code.folder(), code.repo());
        let nearest = CodeShelves::of(shelves)
            .and_then(|all| all.nearest(folder, code.head(), &SteadyGit::default()))
            .map_err(Refusal::of)?;
        let nearest = match nearest {
            Some((at, facts)) if Differs::since(&at, folder)?.is_empty() => {
                return Ok(Ok((at, facts, Read::Nearest(None))));
            }
            nearest => nearest,
        };
        let built = match Company::are_asked_for(shelves) {
            false => Ok(Err(NoFacts::NotAsked(repo.clone()))),
            true => Files::commit_in(folder)
                .map_err(Refusal::of)
                .and_then(|commit| self.facts_at(shelves, (repo, &commit), folder)),
        };
        Ok(match (built, nearest) {
            (Ok(Ok((at, facts))), _) => Ok((at, facts, Read::Folder)),
            (Ok(Err(none)), Some((at, facts))) => {
                Ok((at, facts, Read::Nearest(Some(none.to_string()))))
            }
            (Ok(Err(none)), None) => Err(none.refusal("this folder")),
            (Err(error), Some((at, facts))) => {
                Ok((at, facts, Read::Nearest(Some(error.to_string()))))
            }
            (Err(error), None) => Err(error),
        })
    }

    /// Whether the builds of the daemon, whose shelf is the first of `shelves`, write facts.
    fn are_asked_for(shelves: &[Shelf]) -> bool {
        let daemon = shelves.first();
        daemon.is_some_and(|daemon| daemon.read_by().functions)
    }

    /// The facts of `commit` of `repo`, whose repository lies in `folder`, from the first of `shelves` that has all of them, else
    /// once the daemon built them. Where no build is to be had, those that are left of it; or why there are none.
    fn facts_at(
        &self,
        shelves: &[Shelf],
        (repo, commit): (&Repo, &Sha),
        folder: &Path,
    ) -> Result<Result<(Sha, CommitCode), NoFacts>, Refusal> {
        let at_first = CodeShelves::of(shelves).map_err(Refusal::of)?;
        let built = at_first.coded_as(commit).map_err(Refusal::of)?;
        if let Some(code) = at_first.whole(&built).map_err(Refusal::of)? {
            return Ok(Ok((built, code)));
        }
        let none = match Company::are_asked_for(shelves) {
            false => NoFacts::NotAsked(repo.clone()),
            true => {
                let pointed = Pointed {
                    repo: repo.clone(),
                    base: built.clone(),
                    head: built.clone(),
                };
                let made_by = || self.made_by(&pointed, folder);
                match self.point((pointed.clone(), folder), true, made_by)? {
                    Ok(Pointing::Rests) => {
                        let now = CodeShelves::of(shelves).map_err(Refusal::of)?;
                        if let Some(code) = now.whole(&built).map_err(Refusal::of)? {
                            return Ok(Ok((built, code)));
                        }
                        let mut why = None;
                        for shelf in shelves {
                            why = why.or(shelf.why(&built).map_err(Refusal::of)?);
                        }
                        NoFacts::Left(why.unwrap_or_else(|| {
                            NoIndexWhy::Hindered("its build left none".to_owned())
                        }))
                    }
                    Ok(Pointing::Soon) => {
                        return Ok(Err(NoFacts::Waits(Waits::Soon)));
                    }
                    Ok(Pointing::UnderWay) => {
                        return Ok(Err(NoFacts::Waits(Waits::UnderWay)));
                    }
                    Ok(Pointing::Behind(before)) => {
                        return Ok(Err(NoFacts::Waits(Waits::Behind(before))));
                    }
                    Ok(Pointing::Outside) => NoFacts::Outside,
                    Err(waits) => NoFacts::Waits(waits),
                }
            }
        };
        let left = CodeShelves::of(shelves)
            .and_then(|shelves| shelves.part(&built))
            .map_err(Refusal::of)?;
        Ok(left.map(|code| (built, code)).ok_or(none))
    }

    /// Has the daemon write down how these checks `ran`. One that does not answer changes nothing: they are missing in the count.
    fn count(&self, ran: Vec<Ran>) {
        if ran.is_empty() {
            return;
        }
        let told = self.socket().map(|daemon| {
            let daemon = daemon.clone().restarting_within(Duration::ZERO);
            daemon::ask::<CheckRoute>(&daemon, &ran, TOLD)
        });
        match told {
            Ok(Ok(())) => {}
            Ok(Err(error)) => {
                tracing::debug!(%error, "how the checks ended is not counted")
            }
            Err(error) => tracing::debug!(%error, "how the checks ended is not counted"),
        }
    }
}

impl Start {
    /// The commit where the change to `head` left that of `since`.
    fn of(since: &Indexed, head: &Indexed) -> Result<Sha, Refusal> {
        let (repo, since_repo) = (head.repo(), since.repo());
        if repo != since_repo {
            return Err(CheckArgs::refused(format!(
                "`--since` names a commit of {since_repo}, and the check is about {repo}"
            )));
        }
        let runner = SteadyGit::default();
        let lent = LentRepo::empty(&runner, GIT).map_err(Refusal::of)?;
        let (lent, _) = lent.borrows_of(head.folder()).map_err(Refusal::of)?;
        let (since, head) = (since.head(), head.head());
        let fork = Lends(&lent).fork(since.as_str(), head.as_str());
        let (short, short_head) = (since.short_sha(), head.short_sha());
        let at: Sha = match fork.map_err(Refusal::of)? {
            Fork::At(at) => at.parse().map_err(Refusal::of)?,
            Fork::Apart => {
                return Err(CheckArgs::refused(format!(
                    "{short} and {short_head} have no commit in common"
                )));
            }
            Fork::NotHere => {
                return Err(CheckArgs::refused(format!(
                    "the repository that holds {short_head} has no commit {short}: fetch it first"
                )));
            }
        };
        match at == *head {
            true => Err(CheckArgs::refused(format!(
                "{short} holds {short_head} already: no change lies between them"
            ))),
            false => Ok(at),
        }
    }
}

/// What a change did, as the facts of both ends name it.
trait Between: Sized {
    fn between(
        base: (&Sha, &CommitCode),
        head: (&Sha, &CommitCode),
        folder: &Path,
    ) -> Result<Self, Refusal>;
}

impl Between for Touched {
    /// From one commit of the repository at `folder` to another.
    fn between(
        (base, before): (&Sha, &CommitCode),
        (head, now): (&Sha, &CommitCode),
        folder: &Path,
    ) -> Result<Touched, Refusal> {
        let runner = SteadyGit::default();
        let lent = LentRepo::empty(&runner, GIT).map_err(Refusal::of)?;
        let (lent, _) = lent.borrows_of(folder).map_err(Refusal::of)?;
        let lent = lent.at_most("the lines that the change touches", MOST_LINES);
        let told = |words: &[&str]| -> Result<String, Refusal> {
            let done = lent.git_about((folder, &[base, head]), words);
            let done = done.and_then(Done::checked).map_err(Refusal::of)?;
            Ok(String::from_utf8_lossy(&done.stdout).into_owned())
        };
        let rust: &[&str] = &[":(top,glob)**/*.rs"];
        let diff = told(&[&Change::asked(base, head)[..], rust].concat())?;
        let change = Change::read_all(&diff);
        let stays = change.files.iter().filter(|(_, hunks)| !hunks.gone);
        let stays: Vec<&str> = stays.map(|(file, _)| file.as_ref()).collect();
        let asked: Vec<(&Sha, &str)> = stays.iter().map(|file| (head, *file)).collect();
        let texts = lent.texts(&asked).map_err(Refusal::of)?;
        let texts = texts.into_iter().map(Option::unwrap_or_default);
        let texts: BTreeMap<&str, String> = stays.into_iter().zip(texts).collect();
        let files = change.files.iter().map(|(file, hunks)| {
            let text = texts.get(file.as_ref()).map_or("", String::as_str);
            let touched = TouchedFile {
                parts: hunks.parts.iter().map(Hunk::replaced).collect(),
                items: RustItems::of(text).0,
                came: match (hunks.is_new, hunks.gone) {
                    (true, _) => Came::New,
                    (_, true) => Came::Gone,
                    _ => Came::Stayed,
                },
            };
            (file.to_string(), touched)
        });
        let kept =
            |commit: &Sha| told(&["ls-tree", "-r", "-z", "--name-only", commit.as_str()]);
        let kept = [kept(base)?, kept(head)?];
        let kept: BTreeSet<&str> = kept.iter().flat_map(|all| all.split('\0')).collect();
        let named = before.crates.iter().chain(&now.crates);
        let named = named.flat_map(CrateFacts::files);
        Ok(Touched {
            files: files.collect(),
            unkept: named
                .filter(|file| !kept.contains(file))
                .map(str::to_owned)
                .collect(),
        })
    }
}

trait Replaces {
    /// The lines that it replaces.
    fn replaced(&self) -> Replaced;
}

impl Replaces for Hunk<'_> {
    fn replaced(&self) -> Replaced {
        Replaced {
            old: self.old.clone(),
            new: self.new.clone(),
        }
    }
}

trait Misses {
    /// The crates whose code is not there.
    fn unseen(&self) -> impl Iterator<Item = Unseen>;
}

impl Misses for CommitCode {
    fn unseen(&self) -> impl Iterator<Item = Unseen> {
        self.missing.iter().map(|one| Unseen {
            file: one.root.in_line(),
            lines: None,
            name: None,
            why: Why::NoFacts(one.why.in_line()),
            words: BTreeSet::new(),
        })
    }
}

impl Differs {
    /// The Rust files of the clone at `folder` that read otherwise than at `commit`, those that git does not track among them.
    fn since(commit: &Sha, folder: &Path) -> Result<Vec<Differs>, Refusal> {
        let runner = SteadyGit::default();
        let lent = LentRepo::empty(&runner, GIT).map_err(Refusal::of)?;
        let (lent, _) = lent.borrows_of(folder).map_err(Refusal::of)?;
        let lent = lent.over(folder);
        let told = |words: &[&str]| -> Result<Vec<String>, Refusal> {
            let done = lent.git_about((folder, &[commit]), words);
            let done = done.and_then(Done::checked).map_err(Refusal::of)?;
            let told = String::from_utf8_lossy(&done.stdout);
            let told = told.split('\0').filter(|one| !one.is_empty());
            Ok(told.map(str::to_owned).collect())
        };
        const BUILT: [&str; 2] = [":(top,glob)**/*.rs", ":(top,glob)**/Cargo.toml"];
        // It counts lines, since `--name-only` also names a file whose time alone is another.
        let diff = |filter: &str| -> Result<Vec<String>, Refusal> {
            let words = [
                "-c",
                "diff.autoRefreshIndex=false",
                "diff",
                "--numstat",
                "-z",
                "--no-renames",
                "--no-ext-diff",
                "--no-textconv",
                "--ignore-submodules=all",
                filter,
                commit.as_str(),
                "--",
            ];
            let told = told(&[&words[..], &BUILT[..]].concat())?;
            let names = told.iter().filter_map(|one| one.splitn(3, '\t').nth(2));
            Ok(names.map(str::to_owned).collect())
        };
        let others = ["ls-files", "-z", "--others", "--exclude-standard", "--"];
        let others = told(&[&others[..], &BUILT[..]].concat())?;
        let new = diff("--diff-filter=A")?.into_iter().chain(others);
        let new = new.map(|file| Differs { file, is_new: true });
        let changed = diff("--diff-filter=a")?.into_iter();
        let changed = changed.map(|file| Differs {
            file,
            is_new: false,
        });
        Ok(new.chain(changed).collect())
    }
}

impl Subject {
    /// What no facts tell of, beside what they say of it themselves. A file of a package that no build reads is missed by none.
    fn lacks(&self) -> Result<Vec<Unseen>, Refusal> {
        let crates = &self.facts.crates;
        let is_read = |file: &str| {
            let packages = crates.iter().map(CrateFacts::package);
            packages
                .into_iter()
                .any(|package| Path::new(file).starts_with(package))
        };
        let differ = self.differ.iter();
        let differ: BTreeSet<&str> = differ
            .filter(|one| one.is_new || is_read(&one.file))
            .map(|one| one.file.as_str())
            .collect();
        let texts = self.code.texts(differ.clone())?;
        let differ = differ.into_iter().map(|file| {
            let text = texts.get(file).map_or("", String::as_str);
            let words = text
                .split(|sign: char| !(sign.is_alphanumeric() || sign == '_'))
                .filter(|word| !word.is_empty());
            Unseen {
                file: file.in_line(),
                lines: None,
                name: None,
                why: Why::Differs,
                words: words.map(str::to_owned).collect(),
            }
        });
        Ok(differ.chain(self.facts.unseen()).collect())
    }

    /// Which code it is, and where it was read.
    fn begins(&self) -> String {
        let (repo, head, read_at) = (
            self.code.repo(),
            self.head.short_sha(),
            self.read_at.short_sha(),
        );
        if let Some(start) = &self.start {
            let since = start.at.short_sha();
            let (before, now) = (&start.facts.compiled_for, &self.facts.compiled_for);
            let apart = match before == now {
                true => String::new(),
                false => format!(
                    "the facts of {since} were compiled for {before}, those of {head} for {now}: code for one of them alone counts as \
                     not read\n"
                ),
            };
            return format!(
                "{repo}, what the change from {since} to {head} did\n{apart}\n"
            );
        }
        match self.code.commit_read() {
            Some(_) if self.head == self.read_at => format!("{repo} at {head}\n\n"),
            Some(_) => format!(
                "{repo} at {head}, which changes no code since {read_at}, where it was read\n\n"
            ),
            None => {
                let differ = self.differ.len();
                let why = match &self.read {
                    Read::Folder => {
                        return format!(
                            "{repo} at {head} and this folder, read as it stands; Rust files that changed since: {differ}\n\n"
                        )
                    }
                    Read::Nearest(None) => String::new(),
                    Read::Nearest(Some(why)) => format!(
                        "the last facts answer, since there are none of this folder: {}\n",
                        why.in_line()
                    ),
                };
                format!(
                    "{repo} at {head} and this folder, read at {read_at}; Rust files that differ from that: {differ}\n{why}\n"
                )
            }
        }
    }

    /// The code around each place of `answers` at which a check does not hold, and the line of each that is only listed, by file
    /// and line, as it was read.
    fn shown(
        &self,
        answers: &[Result<Answer, String>],
    ) -> Result<BTreeMap<(String, u32), String>, Refusal> {
        // Of a place that is only listed its own line is enough.
        let mut wanted: BTreeMap<(&str, u32), u32> = BTreeMap::new();
        for answer in answers.iter().flatten() {
            let around = if answer.lists { 0 } else { AROUND };
            for place in answer.shown_places() {
                let most = wanted.entry(place).or_default();
                *most = around.max(*most);
            }
        }
        if wanted.is_empty() {
            return Ok(BTreeMap::new());
        }
        let runner = SteadyGit::default();
        let lent = LentRepo::empty(&runner, GIT).map_err(Refusal::of)?;
        let (lent, _) = lent.borrows_of(self.code.folder()).map_err(Refusal::of)?;
        let files: BTreeSet<&str> = wanted.keys().map(|(file, _)| *file).collect();
        let files: Vec<(&Sha, &str)> = files
            .into_iter()
            .map(|file| (&self.read_at, file))
            .collect();
        let texts = lent.texts(&files).map_err(Refusal::of)?;
        let is_partial = texts.iter().any(Option::is_none)
            && lent.lacks(&[&self.read_at]).map_err(Refusal::of)?;
        let texts: BTreeMap<&str, String> = files
            .iter()
            .zip(texts)
            .filter_map(|((_, file), text)| Some((*file, text?)))
            .collect();
        let differ: BTreeSet<&str> =
            self.differ.iter().map(|one| one.file.as_str()).collect();
        let mut shown = BTreeMap::new();
        for ((file, line), around) in wanted {
            let Some(text) = texts.get(file) else {
                if is_partial {
                    let why = "      this clone has no text of the file: `git fetch --refetch --no-filter` in it fetches all\n";
                    shown.insert((file.to_owned(), line), why.to_owned());
                }
                continue;
            };
            let mut code = String::new();
            if differ.contains(file) {
                code += "      this file reads otherwise in the folder now\n";
            }
            let first = line.saturating_sub(around).max(1);
            let lines = (1..).zip(text.lines());
            let lines = lines
                .skip_while(|(number, _)| *number < first)
                .take_while(|(number, _)| *number <= line.saturating_add(around));
            for (number, one) in lines {
                let mark = if number == line { '>' } else { ' ' };
                writeln!(code, "    {mark} {number:>5} | {one}").ok();
            }
            shown.insert((file.to_owned(), line), code);
        }
        Ok(shown)
    }

    /// What `checks` come to.
    fn told(
        &self,
        checks: &[Check],
        args: &CheckArgs,
        printed: Printed,
    ) -> Result<Told, Refusal> {
        let mut program = Program::new(&self.facts.crates).lacking(self.lacks()?);
        let base = self
            .start
            .as_ref()
            .map(|start| Program::new(&start.facts.crates).lacking(start.facts.unseen()));
        if let Some(start) = &self.start {
            program = program.changed_by(&start.touched);
        }
        let (mut answers, mut ran) = (Vec::new(), Vec::new());
        for check in checks {
            let since = Instant::now();
            let answer = match &base {
                Some(base) => check.run_since(base, &program),
                None => check.run(&program),
            };
            let answer = answer.map_err(|refused| refused.to_string());
            let ended = match &answer {
                Ok(answer) => {
                    let (yes, no, open) = answer.counted();
                    let (yes_unless, no_unless) = answer.unless();
                    Ended::Answered(Places {
                        yes,
                        no,
                        open: open + yes_unless + no_unless,
                    })
                }
                Err(_) => Ended::Refused,
            };
            ran.push(Ran {
                repo: self.code.repo().clone(),
                commit: Some(self.read_at.clone()),
                took: since.elapsed(),
                ended,
            });
            answers.push(answer);
        }
        let codes = answers.iter().map(|answer| match answer {
            Ok(answer) => answer.outcome().code(),
            Err(_) => Outcome::NOT_ASKED,
        });
        let codes = codes.collect();
        let text = self.text(&answers, &program, args, printed.shown())?;
        Ok(Told { text, codes, ran })
    }

    /// The text of `answers` in at most `most` bytes. Where it takes more, first the lists that flags of `args` ask for are left
    /// out, and then the code of each place; or why it is too much even so.
    fn text(
        &self,
        answers: &[Result<Answer, String>],
        program: &Program<'_>,
        args: &CheckArgs,
        most: usize,
    ) -> Result<Result<String, Refusal>, Refusal> {
        let shown = self.shown(answers)?;
        let code = |file: &str, line| shown.get(&(file.to_owned(), line)).cloned();
        let written = |with_lists: bool, code: &dyn Fn(&str, u32) -> Option<String>| {
            let listed = Shown {
                yes: with_lists && args.yes,
                open: with_lists && args.open,
            };
            let mut text = self.begins();
            for answer in answers {
                match answer {
                    Ok(answer) => writeln!(text, "{}", answer.told_with(listed, code)),
                    Err(why) => writeln!(text, "does not run, {why}\n"),
                }
                .ok();
            }
            if with_lists && args.not_read {
                let (serving, tests): (Vec<_>, Vec<_>) =
                    program.unread().iter().partition(|one| one.serves());
                for one in serving {
                    writeln!(text, "not read: {one}, {}", one.why).ok();
                }
                if !tests.is_empty() {
                    let count = tests.len();
                    writeln!(text, "not read: {count} places {}", Why::Test).ok();
                }
            }
            text.shown()
        };
        let mut text = written(true, &code);
        let whole = text.len();
        if whole <= most {
            return Ok(Ok(text));
        }
        let flags = [
            ("`--yes`", args.yes),
            ("`--open`", args.open),
            ("`--not-read`", args.not_read),
        ];
        let flags = flags.iter().filter(|(_, is_asked)| *is_asked);
        let flags: Vec<&str> = flags.map(|(flag, _)| *flag).collect();
        let mut left_out = String::new();
        if !flags.is_empty() {
            let less = written(false, &code);
            writeln!(
                left_out,
                "Left out: {} lines of {}. With them the answer takes {whole} bytes, and {most} are shown.",
                text.lines().count() - less.lines().count(),
                flags.join(" and ")
            )
            .ok();
            text = less + &left_out;
        }
        if text.len() > most {
            writeln!(
                left_out,
                "Left out: the code of each place, since {most} bytes are shown. `co code <file>:<line>` prints that of one."
            )
            .ok();
            text = written(false, &|_, _| None) + &left_out;
        }
        Ok(match text.len() {
            size if size > most => Err(CheckArgs::refused(format!(
                "the answer is too large: {size} bytes without any code, and {most} are shown. Ask about fewer places, as by a line \
                 `where in <folder>`, or one check at a time"
            ))),
            _ => Ok(text),
        })
    }
}
