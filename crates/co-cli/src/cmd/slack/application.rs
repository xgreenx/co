//! `co slack --door`: the application itself. It holds the tokens and the key, and reaches the team through its door
//! alone.

use std::{
    convert::Infallible,
    env,
    ffi::OsStr,
    fmt::Display,
    fs,
    io::{
        self,
        ErrorKind,
    },
    path::{
        Path,
        PathBuf,
    },
    sync::Arc,
};

use co_core::{
    Approvals,
    At,
    Build,
    CommandRunner,
    Env,
    Refusal,
    System,
    daemon::Socket,
};
use co_reader::{
    Answerer,
    ApiKey,
    Ask,
    AskError,
    Asking,
    GivenFile,
    Payer,
    Replied,
    ReplyError,
    Written,
};
use co_slack::{
    Attendant,
    Book,
    ChatQuestion,
    Door,
    Mind,
    Patience,
    Slack,
    SlackHost,
    SlackSettings,
};
use co_sys::OwnFolder as _;
use co_usage::Prices;
use jiff::Timestamp;

use crate::Context;

/// What makes the calls of Slack and of the API: the system's own, which its sandbox lets run.
const CURL: &str = "/usr/bin/curl";
/// The variables that name the two other programs by their real paths, as a sandbox lets no link be followed.
const GIT: &str = "CO_GIT";
const CLAUDE: &str = "CO_CLAUDE";
/// The sessions' home in the application's folder, which holds no token and no key.
const SESSIONS: &str = "claude";

/// The application, ready to run.
pub(crate) struct Application {
    /// Where it keeps its tokens, its key and its record.
    folder: PathBuf,
    answers: Answers,
}

/// Answers from sessions of claude.
pub struct Answers {
    /// What runs claude.
    pub runner: Arc<dyn CommandRunner + Send + Sync>,
    /// The claude to run.
    pub claude: PathBuf,
    /// The git that an answer's look-ups read with.
    pub git: PathBuf,
    /// This program, which serves them.
    pub co: PathBuf,
    /// The company's settings, whose prices are read for each message: they change with the model that `slack.toml` names.
    pub build: Build,
    /// Who pays.
    pub payer: Payer,
    /// The folder the sessions run in.
    pub folder: PathBuf,
    /// The environment of which a session keeps its PATH and its locale.
    pub env: Env,
    /// The patterns of a credential, which no answer may hold.
    pub approvals: Approvals,
}

impl Answers {
    /// What answers by the model of `settings`.
    fn answerer(&self, settings: &SlackSettings) -> Answerer {
        Answerer {
            runner: Arc::clone(&self.runner),
            program: self.claude.clone(),
            model: settings.answers.model.clone(),
            payer: self.payer.clone(),
            folder: self.folder.clone(),
            env: self.env.clone(),
        }
    }

    /// Empties the sessions' folder, where one that was cut off leaves what it was given to read.
    pub fn clear_folder(&self) -> io::Result<()> {
        match fs::remove_dir_all(&self.folder) {
            Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        self.folder.make_own()
    }

    /// The command line that serves the look-ups of an answer.
    fn server(&self) -> Vec<String> {
        let (co, git) = (
            self.co.display().to_string(),
            self.git.display().to_string(),
        );
        vec![
            co,
            "slack".to_owned(),
            "look".to_owned(),
            "--git".to_owned(),
            git,
        ]
    }
}

impl Mind for Answers {
    fn sort(
        &self,
        written: Written<'_>,
        settings: &SlackSettings,
    ) -> Result<Ask, AskError> {
        let prices = Prices::of(&self.build)?;
        self.answerer(settings).sort(written, &prices)
    }

    fn reply(&self, asked: &ChatQuestion<'_>) -> Result<Replied, ReplyError> {
        self.answerer(asked.settings).reply(&Asking {
            question: asked.question,
            thread: asked.thread,
            files: asked.files,
            shelf: asked.shelf,
            level: asked.level,
            rules: asked.rules,
            dollars: asked.settings.limits.dollars_an_answer,
            within: asked.settings.limits.answer_within,
            server: &self.server(),
            sites: &asked.settings.sites,
            approvals: &self.approvals,
        })
    }

    fn weigh(&self, files: &mut [GivenFile], settings: &SlackSettings) {
        let prices = Prices::of(&self.build).unwrap_or_else(|error| {
            tracing::warn!(%error, "slack: files are weighed at the list's prices");
            Prices::default()
        });
        let dollars = settings.limits.dollars_an_answer;
        self.answerer(settings).weigh(files, dollars, &prices);
    }

    fn clean(&self, files: &mut [GivenFile], settings: &SlackSettings) {
        let dollars = settings.limits.dollars_an_answer;
        self.answerer(settings).clean(files, dollars);
    }
}

/// The refusal of the command, for `why`.
pub(crate) fn refused(why: &dyn Display) -> Refusal {
    Refusal::new(format!("co slack: {why}"))
}

impl Application {
    /// The application whose folder lies in the home that `HOME` names.
    pub(crate) fn of(ctx: &Context<'_>) -> Result<Application, Refusal> {
        let folder = ctx.company.home()?.slack_dir();
        let env = ctx.company.env();
        let program = |name: &str| {
            let path = env.0.get(OsStr::new(name)).map(PathBuf::from);
            path.filter(|path| path.is_absolute()).ok_or_else(|| {
                refused(&format_args!("{name} names no program by its whole path"))
            })
        };
        let home = folder.join(SESSIONS);
        let answers = Answers {
            runner: Arc::new(System::default()),
            claude: program(CLAUDE)?,
            git: program(GIT)?,
            co: env::current_exe().map_err(|error| refused(&error))?,
            build: ctx.company.build().clone(),
            payer: Payer::Key {
                key: ApiKey::read(&folder)
                    .map_err(|error| refused(&format_args!("the API key: {error}")))?,
                home: home.clone(),
                curl: PathBuf::from(CURL),
            },
            folder: home,
            env: env.clone(),
            approvals: ctx.company.config()?.approvals.clone(),
        };
        Ok(Application { folder, answers })
    }

    /// Runs until its record can't be written, or it can't start: why. Whoever started it starts it again.
    pub(crate) fn run(self, door: PathBuf) -> Refusal {
        match self.serve(door) {
            Ok(never) => match never {},
            Err(refusal) => refusal,
        }
    }

    fn serve(self, door: PathBuf) -> Result<Infallible, Refusal> {
        let Application { folder, answers } = self;
        let approvals = answers.approvals.clone();
        let team = Door::at(Socket::at(door).map_err(|error| refused(&error))?);
        let slack = Slack::open(SlackHost::Slack, &folder, Path::new(CURL))
            .map_err(|error| refused(&error))?;
        let book = Book::open(&folder, At::from(Timestamp::now()))
            .map_err(|error| refused(&error))?;
        // The record is this process's alone from here, so no other application's session reads there.
        answers.clear_folder().map_err(|error| {
            refused(&format_args!("{}: {error}", answers.folder.display()))
        })?;
        let attendant = Attendant::new(slack, book, team, answers, approvals)
            .map_err(|error| refused(&error))?;
        tracing::info!("co slack: up");
        Arc::new(attendant)
            .run(&folder, Patience::default())
            .map_err(|error| refused(&error))
    }
}
