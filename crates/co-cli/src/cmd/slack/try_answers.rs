//! `co slack ask`: questions put to the application's answerer without Slack, on the caller's own sign-in to Claude.

use std::{
    collections::BTreeSet,
    env,
    fmt,
    fs,
    io,
    panic,
    path::{
        Path,
        PathBuf,
    },
    process::ExitCode,
    str::FromStr,
    sync::Arc,
    thread,
    time::Duration,
};

use clap::Args;
use co_core::{
    Approvals,
    Refusal,
    System,
    attached::FileKind,
    daemon::{
        Route,
        Serves as _,
        ask,
    },
};
use co_github::GitHub;
use co_messages::answer::{
    Answer,
    Asking,
};
use co_reader::{
    Allowance,
    Ask,
    AskError,
    Earlier,
    FileContent,
    FilesTold,
    GivenFile,
    Page,
    Payer,
    Replied,
    Reply,
    ReplyError,
    Shelf,
    SlackLevel,
    Written,
};
use co_slack::{
    ChatQuestion,
    Mind,
    SlackSettings,
};
use co_usage::Tokens;
use serde::{
    Deserialize,
    Serialize,
    de::IgnoredAny,
};
use toml::de::Error as NotToml;

use super::{
    application::Answers,
    merged::{
        Merged,
        TellsRules,
    },
    shelf::TellsShelf,
};
use crate::{
    Context,
    cmd::{
        msg::Print as _,
        word::Quoted,
    },
};

/// How long the service may gather its sources.
const GATHERED: Duration = Duration::from_secs(180);
/// The git that the look-ups read with.
const GIT: &str = "git";

/// `co slack ask`.
#[derive(Debug, Args)]
pub struct TriesAnswers {
    /// The questions, a TOML file: a `[[question]]` each with its `text`, the `thread` before it as a list of `{ by = "Ada",
    /// text = "…" }`, where `by = "you"` is the application's own earlier words, and a `page` with a `name` and a `text` that
    /// this question alone finds beside the sources. `files` are the paths of files that came with it, from the folder of
    /// the TOML file. `kind`, `says`, `never`, `source` and `line` say what a right answer
    /// is, for whoever reads it: they are passed over, as `[commits]` is.
    #[arg(long, value_name = "TOML")]
    file: PathBuf,
    /// A folder of yours whose text files every question finds beside the sources.
    #[arg(long, value_name = "FOLDER")]
    folder: Option<PathBuf>,
}

/// `slack.basis`: what an answer in a channel goes by, for a member.
pub struct BasisRoute;

impl Route for BasisRoute {
    const NAME: &'static str = "slack.basis";
    type Ask = ();
    type Answer = Basis;
    const WRITES: bool = false;
}

/// What an answer in a channel goes by, as it stood at one moment.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Basis {
    /// The commit of the settings.
    pub commit: String,
    /// The settings, as the text of their file.
    pub settings: String,
    /// What an answer keeps to.
    pub rules: String,
    /// What everybody in a channel may be answered from.
    pub shelf: Shelf,
}

/// Tells members what an answer in a channel goes by.
pub struct TellsBasis<G> {
    /// The settings.
    pub settings: Arc<Merged<SlackSettings>>,
    /// What an answer keeps to.
    pub rules: Arc<TellsRules>,
    /// What the application answers from, which is gathered once for both.
    pub shelf: Arc<TellsShelf<G>>,
}

impl<G: GitHub + Send + Sync> Answer<BasisRoute> for TellsBasis<G> {
    fn answer(&self, _: &Asking, (): ()) -> Result<Basis, Refusal> {
        let settings = self.settings.now()?;
        Ok(Basis {
            commit: settings.commit,
            settings: settings.text,
            rules: self.rules.serve(())?,
            shelf: self.shelf.serve(())?.open_to(SlackLevel::Company),
        })
    }
}

/// A file of questions.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Questions {
    #[serde(default, rename = "commits")]
    _commits: IgnoredAny,
    question: Vec<Question>,
}

/// A question, with what stands before it.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Question {
    text: String,
    #[serde(default)]
    thread: Vec<Remark>,
    #[serde(default)]
    files: Vec<PathBuf>,
    page: Option<Sheet>,
    #[serde(default, rename = "kind")]
    _kind: IgnoredAny,
    #[serde(default, rename = "says")]
    _says: IgnoredAny,
    #[serde(default, rename = "never")]
    _never: IgnoredAny,
    #[serde(default, rename = "source")]
    _source: IgnoredAny,
    #[serde(default, rename = "line")]
    _line: IgnoredAny,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Remark {
    by: String,
    text: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Sheet {
    name: String,
    text: String,
}

impl FromStr for Questions {
    type Err = NotToml;

    fn from_str(text: &str) -> Result<Questions, NotToml> {
        toml::from_str(text)
    }
}

impl From<Sheet> for Page {
    /// A page of the caller's, which everybody in a channel may be answered from.
    fn from(Sheet { name, text }: Sheet) -> Page {
        Page {
            name,
            text,
            level: SlackLevel::Company,
        }
    }
}

/// Where the files that questions name lie, and what each is looked at for before anybody reads it.
#[derive(Clone, Copy, Debug)]
pub struct Beside<'b> {
    /// The folder their paths start from.
    pub folder: &'b Path,
    /// The patterns of a credential.
    pub approvals: &'b Approvals,
}

impl Beside<'_> {
    /// The files at `paths`, as they would come from Slack with one question.
    fn files(&self, paths: &[PathBuf]) -> Result<Vec<GivenFile>, Refusal> {
        let mut left = Allowance::default();
        let files = paths.iter().zip(1..).map(|(path, number)| {
            let path = self.folder.join(path);
            let bytes = fs::read(&path).map_err(|e| refused(&path, &e))?;
            let name = path.file_name().unwrap_or_default();
            let content = match left.take(bytes.len() as u64) {
                Ok(()) => FileContent::of(bytes.into(), &mut left, self.approvals),
                Err(why) => FileContent::Left(why),
            };
            Ok(GivenFile {
                number,
                name: name.to_string_lossy().into_owned().into(),
                earlier: false,
                in_mail: false,
                content,
            })
        });
        files.collect()
    }
}

/// A page of the caller's by a name that another one has.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("the sources hold a page {0:?} already: give yours another name")]
pub struct NameTaken(String);

impl Basis {
    /// Puts `page` beside the sources.
    fn add(&mut self, page: Page) -> Result<(), NameTaken> {
        match self.shelf.pages.iter().any(|there| there.name == page.name) {
            true => Err(NameTaken(page.name)),
            false => {
                self.shelf.pages.push(page);
                Ok(())
            }
        }
    }

    /// Puts each text file in `folder` and below it beside the sources, by its path there, and names the files that are
    /// no text.
    pub fn add_folder(&mut self, folder: &Path) -> Result<Vec<PathBuf>, Refusal> {
        let mut no_text = Vec::new();
        for file in Self::files(folder).map_err(|e| refused(folder, &e))? {
            let bytes = fs::read(&file).map_err(|e| refused(&file, &e))?;
            let Ok(text) = String::from_utf8(bytes) else {
                no_text.push(file);
                continue;
            };
            let name = file.strip_prefix(folder).unwrap_or(&file);
            let page = Sheet {
                name: name.display().to_string(),
                text,
            };
            self.add(page.into()).map_err(|e| refused(folder, &e))?;
        }
        Ok(no_text)
    }

    /// The files in `folder` and below it, by name. A link leads nowhere.
    fn files(folder: &Path) -> io::Result<BTreeSet<PathBuf>> {
        let mut files = BTreeSet::new();
        let mut folders = vec![folder.to_owned()];
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(folder)? {
                let entry = entry?;
                let kind = entry.file_type()?;
                if kind.is_dir() {
                    folders.push(entry.path());
                } else if kind.is_file() {
                    files.insert(entry.path());
                }
            }
        }
        Ok(files)
    }

    /// Its settings' commit and each source's.
    fn commits(&self) -> String {
        let files = self.shelf.files.iter();
        let read = files.map(|files| format!("{} at {}", files.repository, files.commit));
        let out = self.shelf.out.iter();
        let out = out.map(|(repo, _)| format!("{repo}, which can't be read now"));
        let sources: BTreeSet<String> = read.chain(out).collect();
        let mut told = format!("the settings at {}\n", self.commit);
        for source in sources {
            told.push_str(&source);
            told.push('\n');
        }
        told
    }

    /// What `mind` makes of each of `questions`, asked by somebody in a channel, with its files, which lie `beside` them.
    /// Each is sorted first, as in Slack, and answered whatever it is sorted as.
    pub fn tried(
        &self,
        questions: Questions,
        beside: Beside<'_>,
        mind: &impl Mind,
    ) -> Result<Vec<Tried>, Refusal> {
        let settings: SlackSettings = self.settings.parse().map_err(Refusal::of)?;
        let mut asked = Vec::new();
        for Question {
            text,
            thread,
            files,
            page,
            ..
        } in questions.question
        {
            let mut basis = self.clone();
            if let Some(page) = page {
                basis.add(page.into()).map_err(Refusal::of)?;
            }
            let thread = thread.into_iter();
            let thread: Vec<Earlier> = thread
                .map(|Remark { by, text }| Earlier { by, text })
                .collect();
            asked.push((text, thread, beside.files(&files)?, basis.shelf));
        }
        let mut tried = Vec::with_capacity(asked.len());
        for some in asked.chunks(settings.limits.at_once.get()) {
            thread::scope(|scope| {
                let settings = &settings;
                let running: Vec<_> = some
                    .iter()
                    .map(|(question, thread, files, shelf)| {
                        let kinds: Vec<FileKind> =
                            files.iter().filter_map(GivenFile::kind).collect();
                        scope.spawn(move || Tried {
                            question: question.clone(),
                            files: files.clone(),
                            sorted: mind.sort(
                                Written {
                                    message: question,
                                    in_task: false,
                                    files: &kinds,
                                },
                                settings,
                            ),
                            replied: mind.reply(&ChatQuestion {
                                question,
                                thread,
                                files,
                                shelf,
                                level: SlackLevel::Company,
                                rules: &self.rules,
                                settings,
                            }),
                        })
                    })
                    .collect();
                for one in running {
                    tried.push(
                        one.join()
                            .unwrap_or_else(|panicked| panic::resume_unwind(panicked)),
                    );
                }
            });
        }
        Ok(tried)
    }
}

/// What became of a question. Each line of the question and of its answer stands behind `> `, so that neither passes for a
/// line of the program.
#[derive(Debug)]
pub struct Tried {
    question: String,
    files: Vec<GivenFile>,
    sorted: Result<Ask, AskError>,
    replied: Result<Replied, ReplyError>,
}

impl Tried {
    /// Whether the answerer had its say: an answer that a check held back is one too.
    pub fn is_tested(&self) -> bool {
        self.sorted.is_ok()
            && match &self.replied {
                Ok(_) => true,
                Err(error) => error.is_held_back(),
            }
    }

    fn cost(spent: &Tokens) -> String {
        let read = spent.input + spent.cache_write + spent.cache_read;
        format!(
            "tokens: {read} read, {} written, ${:.4}",
            spent.output, spent.usd
        )
    }
}

impl fmt::Display for Tried {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "question:\n{}", Quoted(&self.question))?;
        if !self.files.is_empty() {
            writeln!(f, "files: {}", FilesTold(&self.files))?;
        }
        match &self.sorted {
            Ok(ask) => {
                let ask = match ask {
                    Ask::Question => "question",
                    Ask::Unclear => "unclear",
                    Ask::Task => "task: in Slack no answer would follow",
                    Ask::Cancel => "cancel: in Slack no answer would follow",
                };
                writeln!(f, "sorted as: {ask}")?;
            }
            Err(error) => writeln!(f, "sorted as: not tested: {error}")?,
        }
        match &self.replied {
            Ok(Replied { reply, spent }) => {
                match reply {
                    Reply::Told(leaving) => {
                        write!(f, "kind: told\n{}", Quoted(&leaving.text()))?;
                        for proof in leaving.proofs() {
                            writeln!(f, "proof: {proof}")?;
                        }
                    }
                    Reply::Unknown => writeln!(f, "kind: unknown")?,
                    Reply::Unread => writeln!(f, "kind: unread")?,
                    Reply::Security => writeln!(f, "kind: security")?,
                }
                writeln!(f, "{}", Self::cost(spent))
            }
            Err(error) => {
                let what = match error.is_held_back() {
                    true => "held back",
                    false => "not tested",
                };
                writeln!(f, "{what}: {error}")?;
                error
                    .spent()
                    .map_or(Ok(()), |spent| writeln!(f, "{}", Self::cost(spent)))
            }
        }
    }
}

fn refused(at: &Path, why: &dyn fmt::Display) -> Refusal {
    Refusal::new(format!("co slack ask: {}: {why}", at.display()))
}

impl TriesAnswers {
    /// Runs it.
    pub fn run(self, ctx: &mut Context<'_>) -> Result<ExitCode, Refusal> {
        let text = fs::read_to_string(&self.file).map_err(|e| refused(&self.file, &e))?;
        let questions: Questions = text.parse().map_err(|e| refused(&self.file, &e))?;
        let mut basis = ask::<BasisRoute>(ctx.company.daemon()?, &(), GATHERED)?;
        if let Some(folder) = &self.folder {
            for file in basis.add_folder(folder)? {
                ctx.out.print(format!(
                    "left out, since it is no text: {}\n",
                    file.display()
                ))?;
            }
        }
        let folder = tempfile::tempdir().map_err(Refusal::of)?;
        let answers = Answers {
            runner: Arc::new(System::default()),
            claude: ctx.company.home()?.claude(),
            git: PathBuf::from(GIT),
            co: env::current_exe().map_err(Refusal::of)?,
            build: ctx.company.build().clone(),
            payer: Payer::Caller,
            folder: folder.path().to_owned(),
            env: ctx.company.env().clone(),
            approvals: ctx.company.config()?.approvals.clone(),
        };
        ctx.out.print(basis.commits())?;
        let beside = Beside {
            folder: self.file.parent().unwrap_or(Path::new(".")),
            approvals: &answers.approvals,
        };
        let tried = basis.tried(questions, beside, &answers)?;
        for one in &tried {
            ctx.out.print(format!("\n{one}"))?;
        }
        let untested = tried.iter().filter(|one| !one.is_tested()).count();
        ctx.out.print(format!(
            "\n{} questions, {untested} not tested\n",
            tried.len()
        ))?;
        Ok(match untested {
            0 => ExitCode::SUCCESS,
            _ => ExitCode::FAILURE,
        })
    }
}
