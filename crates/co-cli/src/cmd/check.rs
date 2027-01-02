//! `co check`: what must hold in the code, written as a check in the language of `co-intents` and asked of each place by the
//! facts that the builds left of a commit.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    env,
    fmt::Write as _,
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
    CommitCode,
    Shelf,
    Why as NoIndexWhy,
};
use co_core::{
    Refusal,
    Repo,
    Sha,
    ShortSha as _,
    SteadyGit,
    daemon,
};
use co_intents::{
    Answer,
    Check,
    CrateFacts,
    Found,
    Outcome,
    Program,
    Shown,
    Truth,
    Unseen,
    WORDS,
    Why,
};
use co_messages::queue::QueueCheck;
use co_review::reading::Printed;
use co_run::LentRepo;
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

It answers by the nearest commit at or before the clone's last one whose facts a build left. Rust files that read otherwise in \
the folder are named as not read.

It ends with 0 where all hold; with 1 where one does not hold; with 2 where a check does not run; and with 3 where none fails and \
something is not known, nothing is meant, or code that serves was not read.")]
pub struct CheckArgs {
    /// Ask about this commit, branch or tag of the clone, or of another repository as `<owner>/<name>@<commit or branch>`. One
    /// without facts is built first.
    #[arg(long, value_name = "commit")]
    at: Option<At>,
    /// List also the places at which a check holds.
    #[arg(long)]
    yes: bool,
    /// List all places that are not known, in the place of the first ones.
    #[arg(long)]
    open: bool,
    /// List all code that was not read, and why.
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
    /// The Rust files that read otherwise than there.
    differ: Vec<Differs>,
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

/// Text that strangers wrote, without the signs that move what a terminal shows.
trait Shows {
    fn shown(&self) -> String;
}

impl Shows for str {
    fn shown(&self) -> String {
        let moves = |sign: char| {
            (sign.is_control() && !matches!(sign, '\n' | '\t'))
                || matches!(sign, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        };
        let mut shown = String::with_capacity(self.len());
        for sign in self.chars() {
            match moves(sign) {
                true => shown.extend(sign.escape_unicode()),
                false => shown.push(sign),
            }
        }
        shown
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
        let checks = match Check::read(&text) {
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

    fn refused(why: impl std::fmt::Display) -> Refusal {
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

    /// The line of a call that gave no answer; none where its repository is not known.
    fn without_answer(&self, company: &Company<'_>, ended: Ended) -> Vec<Ran> {
        let repo = match &self.at {
            Some(At::Of(repo, _) | At::Begins(repo, _) | At::Newest(repo, _)) => {
                Some(repo.clone())
            }
            Some(At::Here(_)) | None => env::current_dir()
                .ok()
                .zip(company.records_home().ok())
                .and_then(|(folder, home)| Here::of(&folder, &home).ok())
                .map(|here| here.repo),
        };
        let ran = repo.map(|repo| Ran {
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
        let code = match &self.at {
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
        let found = match self.at {
            Some(_) => {
                match company.facts_at(&shelves, (code.repo(), &head), code.folder())? {
                    Ok(found) => found,
                    Err(why) => return Ok(Err(why)),
                }
            }
            None => {
                let runner = SteadyGit::default();
                let mut found = None;
                for shelf in &shelves {
                    let is_exact =
                        found.as_ref().is_some_and(|(read_at, _)| *read_at == head);
                    if is_exact {
                        break;
                    }
                    let nearest = shelf
                        .nearest_code(code.folder(), &head, &runner)
                        .map_err(Refusal::of)?;
                    if found.is_none()
                        || nearest
                            .as_ref()
                            .is_some_and(|(read_at, _)| *read_at == head)
                    {
                        found = nearest;
                    }
                }
                match found {
                    Some(found) => found,
                    None => {
                        let (repo, short) = (code.repo(), head.short_sha());
                        let why = match daemon.read_by().functions {
                            true => format!(
                                "no commit of {repo} at or before {short} has facts yet: `--at {head}` has the daemon build them"
                            ),
                            false => CheckArgs::not_asked_for(repo),
                        };
                        return Ok(Err(CheckArgs::refused(why)));
                    }
                }
            }
        };
        let (read_at, facts) = found;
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
            differ,
        }))
    }

    fn not_asked_for(repo: &Repo) -> String {
        format!(
            "no build writes the facts of {repo}: the check itself is fine, and `functions` in the company's `compiles.toml` names \
             the repositories that have them"
        )
    }
}

impl Company<'_> {
    /// The facts of `commit` of `repo`, whose repository lies in `folder`, from the first of `shelves` that has them, else once
    /// the daemon built them; or why there are none.
    fn facts_at(
        &self,
        shelves: &[Shelf],
        (repo, commit): (&Repo, &Sha),
        folder: &Path,
    ) -> Result<Result<(Sha, CommitCode), Refusal>, Refusal> {
        let here = || -> Result<Option<(Sha, CommitCode)>, Refusal> {
            for shelf in shelves {
                if let Some(code) = shelf.code_of(commit).map_err(Refusal::of)? {
                    return Ok(Some(code));
                }
            }
            Ok(None)
        };
        if let Some(found) = here()? {
            return Ok(Ok(found));
        }
        let none = |why: String| {
            Ok(Err(CheckArgs::refused(format!(
                "no facts of {}: {why}",
                commit.short_sha()
            ))))
        };
        let Some(daemon) = shelves.first() else {
            return none("no folder holds any".to_owned());
        };
        if !daemon.read_by().functions {
            return Ok(Err(CheckArgs::refused(CheckArgs::not_asked_for(repo))));
        }
        let built = daemon.coded_as(commit).map_err(Refusal::of)?;
        let pointed = Pointed {
            repo: repo.clone(),
            base: built.clone(),
            head: built.clone(),
        };
        let is_outside = || self.is_outside(&pointed, folder);
        let waits = match self.point((pointed.clone(), folder), true, is_outside)? {
            Some(Pointing::Rests) => {
                if let Some(found) = here()? {
                    return Ok(Ok(found));
                }
                let mut why = None;
                for shelf in shelves {
                    why = why.or(shelf.why(&built).map_err(Refusal::of)?);
                }
                Waits::Ended(why.unwrap_or_else(|| {
                    NoIndexWhy::Hindered("its build left none".to_owned())
                }))
            }
            Some(Pointing::Soon) => Waits::Soon,
            Some(Pointing::UnderWay) => Waits::UnderWay,
            Some(Pointing::Behind(before)) => Waits::Behind(before),
            Some(Pointing::Outside) => {
                return none(format!(
                    "{OUTSIDE}. The check itself is fine: ask it of the commit that the change starts from, with `--at <that commit>`, \
                     and read the change by hand"
                ));
            }
            None => Waits::NoDaemon,
        };
        match &waits {
            Waits::Ended(why) => none(why.to_string()),
            waits => none(format!(
                "{waits}. The check itself is fine: ask it again then"
            )),
        }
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

impl Differs {
    /// The Rust files of the clone at `folder` that read otherwise than at `commit`, those that git does not track among them.
    fn since(commit: &Sha, folder: &Path) -> Result<Vec<Differs>, Refusal> {
        let runner = SteadyGit::default();
        let lent = LentRepo::empty(&runner, GIT).map_err(Refusal::of)?;
        let (lent, _) = lent.borrows_of(folder).map_err(Refusal::of)?;
        let lent = lent.over(folder);
        let names = |words: &[&str]| -> Result<Vec<String>, Refusal> {
            let done = lent.git(words).map_err(Refusal::of)?;
            let done = done.checked().map_err(Refusal::of)?;
            let names = String::from_utf8_lossy(&done.stdout);
            let names = names.split('\0').filter(|name| !name.is_empty());
            Ok(names.map(str::to_owned).collect())
        };
        const BUILT: [&str; 2] = [":(top,glob)**/*.rs", ":(top,glob)**/Cargo.toml"];
        let diff = |filter: &str| {
            let words = [
                "-c",
                "diff.autoRefreshIndex=false",
                "diff",
                "--name-only",
                "-z",
                "--no-renames",
                "--no-ext-diff",
                "--no-textconv",
                "--ignore-submodules=all",
                filter,
                commit.as_str(),
                "--",
            ];
            names(&[&words[..], &BUILT[..]].concat())
        };
        let others = ["ls-files", "-z", "--others", "--exclude-standard", "--"];
        let others = names(&[&others[..], &BUILT[..]].concat())?;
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
                file: file.to_owned(),
                lines: None,
                name: None,
                why: Why::Differs,
                words: words.map(str::to_owned).collect(),
            }
        });
        let missing = self.facts.missing.iter().map(|one| Unseen {
            file: one.root.clone(),
            lines: None,
            name: None,
            why: Why::NoFacts(one.why.clone()),
            words: BTreeSet::new(),
        });
        Ok(differ.chain(missing).collect())
    }

    /// Which code it is, and where it was read.
    fn begins(&self) -> String {
        let (repo, head, read_at) = (
            self.code.repo(),
            self.head.short_sha(),
            self.read_at.short_sha(),
        );
        match self.code.commit_read() {
            Some(_) if self.head == self.read_at => format!("{repo} at {head}\n\n"),
            Some(_) => format!(
                "{repo} at {head}, which changes no code since {read_at}, where it was read\n\n"
            ),
            None => format!(
                "{repo} at {head} and this folder, read at {read_at}; Rust files that differ from that: {}\n\n",
                self.differ.len()
            ),
        }
    }

    /// The code around each place of `answers` at which a check does not hold, by file and line, as it was read.
    fn shown(
        &self,
        answers: &[Result<Answer, String>],
    ) -> Result<BTreeMap<(String, u32), String>, Refusal> {
        let places = answers.iter().flatten().flat_map(|answer| &answer.places);
        let noes = places.filter(|place| matches!(place.truth, Truth::DoesNotHold(_)));
        let noes: BTreeSet<(&str, u32)> = noes
            .map(|place| (place.file.as_str(), place.line))
            .collect();
        if noes.is_empty() {
            return Ok(BTreeMap::new());
        }
        let runner = SteadyGit::default();
        let lent = LentRepo::empty(&runner, GIT).map_err(Refusal::of)?;
        let (lent, _) = lent.borrows_of(self.code.folder()).map_err(Refusal::of)?;
        let files: BTreeSet<&str> = noes.iter().map(|(file, _)| *file).collect();
        let files: Vec<(&Sha, &str)> = files
            .into_iter()
            .map(|file| (&self.read_at, file))
            .collect();
        let texts = lent.texts(&files).map_err(Refusal::of)?;
        let texts: BTreeMap<&str, String> = files
            .iter()
            .zip(texts)
            .filter_map(|((_, file), text)| Some((*file, text?)))
            .collect();
        let differ: BTreeSet<&str> =
            self.differ.iter().map(|one| one.file.as_str()).collect();
        let mut shown = BTreeMap::new();
        for (file, line) in noes {
            let Some(text) = texts.get(file) else {
                continue;
            };
            let mut code = String::new();
            if differ.contains(file) {
                code += "      this file reads otherwise in the folder now\n";
            }
            let first = line.saturating_sub(AROUND).max(1);
            let lines = (1..).zip(text.lines());
            let lines = lines
                .skip_while(|(number, _)| *number < first)
                .take_while(|(number, _)| *number <= line.saturating_add(AROUND));
            for (number, one) in lines {
                let mark = if number == line { '>' } else { ' ' };
                writeln!(code, "    {mark} {number:>5} | {one}").ok();
            }
            shown.insert((file.to_owned(), line), code);
        }
        Ok(shown)
    }

    /// What `checks` come to. Where the session does not show all of it, the code around each no is left out.
    fn told(
        &self,
        checks: &[Check],
        args: &CheckArgs,
        printed: Printed,
    ) -> Result<Told, Refusal> {
        let program = Program::new(&self.facts.crates).lacking(self.lacks()?);
        let (mut answers, mut ran) = (Vec::new(), Vec::new());
        for check in checks {
            let since = Instant::now();
            let answer = check.run(&program).map_err(|refused| refused.to_string());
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
        let shown = self.shown(&answers)?;
        let code = |place: &Found| shown.get(&(place.file.clone(), place.line)).cloned();
        let listed = Shown {
            yes: args.yes,
            open: args.open,
        };
        let codes = answers.iter().map(|answer| match answer {
            Ok(answer) => answer.outcome().code(),
            Err(_) => Outcome::NOT_ASKED,
        });
        let codes = codes.collect();
        let written = |code: &dyn Fn(&Found) -> Option<String>| {
            let mut text = self.begins();
            for answer in &answers {
                match answer {
                    Ok(answer) => writeln!(text, "{}", answer.told_with(listed, code)),
                    Err(why) => writeln!(text, "does not run, {why}\n"),
                }
                .ok();
            }
            if args.not_read {
                for one in program.unread() {
                    writeln!(text, "not read: {one}, {}", one.why).ok();
                }
            }
            text.shown()
        };
        let mut text = written(&code);
        let whole = text.len();
        let most = printed.shown();
        if whole > most {
            text = written(&|_| None);
            writeln!(
                text,
                "The code around each no is left out: with it the answer takes {whole} bytes, and {most} are shown. `co code <file>:<line>` \
                 prints that of one."
            )
            .ok();
        }
        let text = match text.len() {
            size if size > most => Err(CheckArgs::refused(format!(
                "the answer is too large: {size} bytes without any code, and {most} are shown. Ask about fewer places, as by a line \
                 `where in <folder>`, or one check at a time"
            ))),
            _ => Ok(text),
        };
        Ok(Told { text, codes, ran })
    }
}
