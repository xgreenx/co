//! `co shape`: a fresh architect's answer to one question about the design of a row.

use std::{
    env,
    fs,
    io,
    path::{
        Path,
        PathBuf,
    },
    process::ExitCode,
    sync::{
        Arc,
        mpsc,
    },
    thread,
    time::{
        Duration,
        Instant,
    },
};

use clap::{
    ArgGroup,
    Args,
    Subcommand,
};
use co_callers::Files;
use co_core::{
    ARCHITECT,
    ChangeName,
    Env,
    Home,
    PullRequestRef,
    Refusal,
    Repo,
    ShapeAsked,
    ShortSha as _,
    System,
    TaskId,
    company::{
        REPOSITORY,
        main_ref,
        places,
    },
};
use co_github::{
    Checkout,
    GitHub as _,
    GitReads as _,
    Mirrors,
    Source,
};
use co_messages::{
    envelope::{
        AnsweredBy,
        Kind,
    },
    members::Staff as _,
    queue::QueueCheck,
};
use co_review::shape::{
    Looked,
    ShapeToml,
    Told,
};
use co_roles::roles::AGENTS;
use co_staff::{
    agent::{
        Folders,
        Spent,
    },
    architect::Architect,
};
use co_store::{
    action::Action,
    order::Subtask,
    settings::SettingsSet,
    store::ReadStore,
};
use co_sys::FileLock;
use tempfile::TempDir;

use crate::{
    Checked,
    Command,
    Company,
    Context,
    about::About,
    cmd::{
        doers::FetchesAs as _,
        msg::{
            BodyFile,
            Print as _,
        },
    },
    main_head::MainHead,
};

/// Let an architect with an empty memory look at the design of a row, once on its shape in words before the code and once
/// on the code of a request. It knows its card, what the row gives and what was decided of it, and gets one question. Its
/// answer is a proposal, for whoever has the row and for the architect who reviews it.
#[derive(Debug, Args)]
pub struct ShapeArgs {
    #[command(subcommand)]
    what: What,
}

#[derive(Debug, Subcommand)]
enum What {
    /// Ask about a row. A shape in words is read against the newest files of the repositories that the row's files name; the
    /// code of a request in a clone at its head, unless its answer about that commit is there already. It takes some two minutes.
    Ask(AskArgs),
    /// The proposal of the last answer is taken.
    Taken(ShapedRow),
    /// It is not, and why: the next question about the row says so.
    Not {
        #[command(flatten)]
        at: ShapedRow,
        /// Why, in one line.
        why: String,
    },
}

/// The row a shape is of.
#[derive(Debug, Args)]
struct ShapedRow {
    /// The task.
    id: TaskId,
    /// The row's short name, the first word of its first cell.
    row: String,
}

#[derive(Debug, Args)]
#[command(group(ArgGroup::new("looked").required(true).args(["body_file", "code"])))]
struct AskArgs {
    #[command(flatten)]
    at: ShapedRow,
    /// The shape in words, before the code; - reads standard input.
    #[arg(long, value_name = "path")]
    body_file: Option<BodyFile>,
    /// `architect`: the shape goes with the answer below it, as one message that asks for a yes, to the questions about this
    /// row, which a free architect answers in a conversation of their own; to the role where no architect's chat changes its
    /// conversation.
    #[arg(long, value_name = "role", requires = "body_file")]
    to: Option<String>,
    /// The request whose code it reads, checked out here at its head.
    #[arg(long, value_name = "url")]
    code: Option<PullRequestRef>,
}

/// An architect with an empty memory and the card of main's newest commit.
pub(crate) struct FreshArchitect<'a> {
    /// The company's main checkout.
    pub(crate) main: &'a Path,
    /// Whose claude it is.
    pub(crate) home: &'a Home,
    /// The environment of who starts it.
    pub(crate) env: &'a Env,
    /// How long it has, and what it may cost.
    pub(crate) settings: &'a ShapeToml,
}

/// How its answer to one question ended.
pub(crate) struct Ended {
    /// How long it took.
    pub(crate) seconds: u64,
    /// What it answered; none where no answer came.
    pub(crate) answer: Option<String>,
    /// Why none came.
    pub(crate) failed: Option<String>,
    /// What it spent; none where claude did not say.
    pub(crate) spent: Option<Spent>,
}

/// The turns of the questions about requests' code: one about a request runs at a time, whoever asks, and it ends once its
/// answer is written.
pub struct LookTurns(PathBuf);

impl LookTurns {
    /// How long a question may keep the next one waiting, which is longer than an architect has.
    const WAITS: Duration = Duration::from_secs(10 * 60);

    /// Those in `members`, the folder that the members' commands write.
    pub fn of(members: &Path) -> LookTurns {
        LookTurns(members.join("shapes"))
    }

    /// The turn of a question about `pr`, once no other has it; `waits` runs before a wait for that. Its end is the drop, or
    /// that of the process.
    pub fn take(
        &self,
        pr: &PullRequestRef,
        waits: impl FnOnce() -> Result<(), Refusal>,
    ) -> Result<FileLock, Refusal> {
        self.take_within(pr, LookTurns::WAITS, waits)
    }

    /// The same, refused where another has it for longer than `most`.
    pub fn take_within(
        &self,
        pr: &PullRequestRef,
        most: Duration,
        waits: impl FnOnce() -> Result<(), Refusal>,
    ) -> Result<FileLock, Refusal> {
        let folder = self.0.join(pr.repo.as_str());
        let path = folder.join(format!("{}.lock", pr.number));
        let failed =
            |error: io::Error| Refusal::new(format!("{}: {error}", path.display()));
        fs::create_dir_all(&folder).map_err(failed)?;
        if let Some(turn) = FileLock::try_open(&path).map_err(failed)? {
            return Ok(turn);
        }
        waits()?;
        let (tells, told) = mpsc::channel();
        let lock = path.clone();
        // A turn that comes after the deadline finds nobody, and ends.
        thread::spawn(move || tells.send(FileLock::open(&lock)));
        match told.recv_timeout(most) {
            Ok(turn) => turn.map_err(failed),
            Err(_) => Err(Refusal::new(format!(
                "another question about {pr} runs for more than {} s: ask again later.",
                most.as_secs()
            ))),
        }
    }
}

/// The newest files of the repositories that a shape in words is for.
pub struct Today {
    /// Where they are fetched from.
    pub source: Source,
}

/// The files of several repositories in one folder.
pub struct Laid {
    /// The folder, which goes with this.
    pub folder: TempDir,
    /// Those whose files did not fetch, and why.
    missing: Vec<(Repo, Refusal)>,
}

impl Laid {
    /// What the question says of those that did not fetch, a line each.
    pub fn told(&self) -> String {
        let missing = self.missing.iter();
        missing
            .map(|(repo, _)| {
                format!("\nThe files of {repo} are missing: they did not fetch.\n")
            })
            .collect()
    }
}

impl Today {
    /// Those at GitHub and on this computer; the company's own come from its main checkout, `main`.
    fn of(place: &Company<'_>, main: &Path) -> Result<Today, Refusal> {
        let mut source = Source::github(place.build().fetches_as())
            .with_places(places(), place.home()?);
        if let Ok(own) = REPOSITORY.parse() {
            let checkout = Checkout {
                folder: main.to_owned(),
                main: main_ref().to_owned(),
            };
            source.checkouts.insert(own, checkout);
        }
        Ok(Today { source })
    }

    /// Lays the files of `repos` into a folder of their own: one repository's at its root, those of several each below its
    /// full name. Refused where none of them fetched.
    pub fn laid(self, repos: &[Repo]) -> Result<Laid, Refusal> {
        let made =
            |error: io::Error| Refusal::new(format!("no folder for the files: {error}"));
        let folder = tempfile::tempdir().map_err(made)?;
        let copies = tempfile::tempdir().map_err(made)?;
        let mirrors = Mirrors {
            folder: copies.path().to_owned(),
            source: self.source,
            forks: Arc::default(),
        };
        let lay = &|repo: &Repo| {
            let at = match repos {
                [_] => folder.path().to_owned(),
                _ => folder.path().join(repo.as_str()),
            };
            mirrors.of(repo).fetch_newest().map_err(Refusal::of)?;
            let copy = mirrors.of(repo);
            let files = Files {
                clone: copy.git_dir(),
                commit: &copy.newest().map_err(Refusal::of)?,
                runner: &System::default(),
            };
            files.lay_to_read(&at)
        };
        let mut missing: Vec<(Repo, Refusal)> = thread::scope(|scope| {
            let laying: Vec<_> = repos
                .iter()
                .map(|repo| (repo, scope.spawn(move || lay(repo))))
                .collect();
            let ended = laying.into_iter().filter_map(|(repo, laid)| {
                let broke = |_| Err(Refusal::new("its fetch broke off"));
                let why = laid.join().unwrap_or_else(broke).err()?;
                Some((repo.clone(), why))
            });
            ended.collect()
        });
        match missing.len() == repos.len() {
            true => Err(missing
                .pop()
                .map_or_else(|| Refusal::new("no repository to read"), |(_, why)| why)),
            false => Ok(Laid { folder, missing }),
        }
    }
}

impl FreshArchitect<'_> {
    /// Starts it in `folder`, the one it reads, with all it is told and asked, and waits for its end.
    pub(crate) fn asked(&self, text: String, folder: &Path) -> Result<Ended, Refusal> {
        let main = MainHead::of(self.env, self.main);
        let card = main.file(&main.pin()?, &format!("{AGENTS}/{ARCHITECT}.md"))?;
        let architect = Architect {
            card,
            text,
            folder: Folders::of(&[folder.to_owned()], self.home).map_err(Refusal::of)?,
            effort: self.settings.effort.clone(),
            dollars: self.settings.dollars,
            within: self.settings.within(),
        };
        let began = Instant::now();
        let answered = architect.answer(&System::default(), self.home, self.env);
        let seconds = began.elapsed().as_secs();
        Ok(match answered {
            Ok(answer) if answer.text.trim().is_empty() => Ended {
                seconds,
                answer: None,
                failed: Some("the answer was empty".to_owned()),
                spent: Some(answer.spent),
            },
            Ok(answer) => Ended {
                seconds,
                answer: Some(answer.text),
                failed: None,
                spent: Some(answer.spent),
            },
            Err(error) => {
                tracing::warn!(%error, "co shape: no answer came");
                Ended {
                    seconds,
                    answer: None,
                    failed: Some(error.to_string()),
                    spent: error.spent().cloned(),
                }
            }
        })
    }
}

impl What {
    fn at(&self) -> &ShapedRow {
        match self {
            What::Ask(ask) => &ask.at,
            What::Taken(at) | What::Not { at, .. } => at,
        }
    }
}

impl Command for ShapeArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Forward
    }

    fn about(&self) -> Option<About> {
        let at = self.what.at();
        Some(About::default().rows([&at.row]).within(&at.id))
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let place = &ctx.company;
        let settings = ShapeToml::of(place.build())?;
        let unset = || Refusal::new("no settings say what is asked about a shape.");
        let out = &mut *ctx.out;
        match self.what {
            What::Taken(at) => {
                place
                    .acting(place.store(&checked)?)?
                    .settle_shape(&at.id, &at.row, None)?;
                out.print(format_args!("Noted: taken.\n"))?;
            }
            What::Not { at, why } => {
                let mut co = place.acting(place.store(&checked)?)?;
                co.settle_shape(&at.id, &at.row, Some(&why))?;
                out.print(format_args!("Noted: not taken.\n"))?;
            }
            What::Ask(ask) => {
                let settings = settings.ok_or_else(unset)?;
                let mut co = place.acting(place.store(&checked)?)?;
                let ShapedRow { id, row } = &ask.at;
                let here = env::current_dir()
                    .map_err(|e| Refusal::new(format!("no working folder: {e}")))?;
                let words = ask.body_file.as_ref().map(BodyFile::read).transpose()?;
                // Held until the answer is written.
                let turn = ask
                    .code
                    .as_ref()
                    .map(|url| {
                        LookTurns::of(&place.members_dir()?).take(url, || {
                            out.print(format_args!(
                                "waiting for the answer of another question about {url}, which runs now\n"
                            ))?;
                            Ok(())
                        })
                    })
                    .transpose()?;
                let (head, files) = match &ask.code {
                    None => (None, Vec::new()),
                    Some(url) => {
                        let github = place.github()?;
                        let pr =
                            github.pull_request(Some(&url.to_string()), None, &here)?;
                        if let Some(told) = co.looked_at(id, row, (url, &pr.head_sha))? {
                            out.print(format_args!(
                                "{url} was looked at at {}, its newest commit, and this answer stands:\n\n{}",
                                pr.head_sha.short_sha(),
                                Told {
                                    task: id,
                                    asked: &told.asked,
                                    open: told.settled.is_none(),
                                }
                            ))?;
                            return Ok(ExitCode::SUCCESS);
                        }
                        if place.git()?.commit(&here, "HEAD")?.as_ref()
                            != Some(&pr.head_sha)
                        {
                            return Err(Refusal::new(format!(
                                "check {url} out here at {} first: the architect reads this folder.",
                                pr.head_sha.short_sha()
                            )));
                        }
                        let base = pr.base_sha.as_ref().ok_or_else(|| {
                            Refusal::new(format!(
                                "GitHub tells no base commit of {url}: ask again."
                            ))
                        })?;
                        let change =
                            github.whole_compare(&url.repo, base, &pr.head_sha)?;
                        if change.files.is_empty() {
                            return Err(Refusal::new(format!(
                                "{url} changes nothing beside its base."
                            )));
                        }
                        (Some(pr.head_sha), change.files)
                    }
                };
                let reads = match ask.code {
                    Some(_) => None,
                    None => Some(co.repos_to_read(id, row)?),
                };
                let looked = match (&ask.code, &head, &reads) {
                    (Some(pr), Some(head), _) => Looked::Code {
                        pr,
                        head,
                        files: &files,
                    },
                    (_, _, Some(reads)) => Looked::Words {
                        shape: words.as_deref().unwrap_or_default(),
                        reads,
                    },
                    _ => return Err(Refusal::new("name a shape or a request.")),
                };
                if ask.to.as_ref().is_some_and(|to| to != ARCHITECT) {
                    return Err(Refusal::new(
                        "a shape goes to no member by name: `--to architect` has a free architect answer it.",
                    ));
                }
                let mut posed = co.pose(&settings, id, row, looked)?;
                // Before the question, whose answer is paid for.
                let to = match &ask.to {
                    None => None,
                    Some(_) => {
                        let on = Subtask {
                            task: id.clone(),
                            row: posed.row.clone(),
                        };
                        let set = SettingsSet::of(place.build()).map_err(Refusal::of)?;
                        let staff: &ReadStore = place.reader()?;
                        Some(staff.reach()?.asks_at(
                            &Action::research(ARCHITECT, on),
                            &staff.exchanged(&set)?,
                            staff.researches()?,
                            &set.config.roles,
                        )?)
                    }
                };
                let main = place.main_checkout()?;
                let repos = reads.map_or_else(Vec::new, |reads| reads.repos);
                let today = match &repos[..] {
                    [] => None,
                    repos => {
                        let laid = Today::of(place, &main)?.laid(repos)?;
                        for (repo, why) in &laid.missing {
                            tracing::warn!(%repo, %why, "co shape: the architect does not get its files");
                        }
                        posed.text.push_str(&laid.told());
                        Some(laid.folder)
                    }
                };
                let ended = FreshArchitect {
                    main: &main,
                    home: place.home()?,
                    env: place.env(),
                    settings: &settings,
                }
                .asked(posed.text, today.as_ref().map_or(&here, TempDir::path))?;
                if let Some(spent) = &ended.spent {
                    // The answer is paid for: it is told and kept all the same.
                    if let Err(error) = place.add_job(&spent.job(place.now())) {
                        tracing::warn!(%error, "co shape: `co usage` does not count this job");
                    }
                }
                let asked = ShapeAsked {
                    row: posed.row,
                    pr: ask.code.clone().map(|code| ChangeName::from(code).into()),
                    head,
                    seconds: ended.seconds,
                    answer: ended.answer,
                    failed: ended.failed,
                };
                let asked = co.without_credentials(asked);
                let told = Told {
                    task: id,
                    asked: &asked,
                    open: true,
                }
                .to_string();
                out.print(&told)?;
                co.note_shape(id, asked)?;
                drop(turn);
                if let Some((to, shape)) = to.as_deref().zip(words) {
                    let text = format!("{}\n\n---\n\n{told}", shape.trim_end());
                    let sent = place.tell(to, text, Kind::Ask(AnsweredBy::Words)).map_err(|why| {
                        Refusal::new(format!(
                            "the answer is kept, the shape is not sent: {why}\nSend it by `co msg send {to} --ask --body-file -`."
                        ))
                    })?;
                    out.print(format_args!("sent to {sent}\n"))?;
                }
            }
        }
        Ok(ExitCode::SUCCESS)
    }
}
