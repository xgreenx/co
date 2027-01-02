//! `msg`: the company's messages, and what the ringer that wakes their readers knows.

mod asks;
mod changed;
mod filtered;
mod inbox;
mod list;
pub mod outbox;
pub mod ring;
mod send;
mod taken;
mod wait;

pub use asks::{
    GateArg,
    GateSwitch,
    Hand,
    Park,
};
pub use changed::MergeFolder;
pub use inbox::{
    Inbox,
    MarkRead,
    Prompt,
    RelaidArgs,
    ShortenedArgs,
    Show,
    Unread,
};
pub use list::{
    List,
    Since,
};
pub(crate) use send::Sent;
pub use send::{
    BodyFile,
    Send,
};
pub use taken::Take;
pub use wait::{
    Timeout,
    Wait,
};

use crate::{
    Company,
    piped::Output,
};
use clap::Subcommand;
use co_core::{
    ARCHITECT,
    Build,
    CLAUDE_CHILD,
    CompanySession,
    Env,
    Group,
    Home,
    MergeTable,
    PullRequestRef,
    QuestionId,
    Refusal,
    Sha,
    daemon::{
        Daemon,
        Socket,
        StoreId,
        StoreKind,
    },
};
use co_github::GitHub;
use co_messages::{
    envelope::MessageId,
    msg::acted::AskedAct,
    queue::QueueCheck,
};
use co_review::{
    asked_row::AskedRow,
    merge::MergeWay,
};
use co_roles::knowledge::Checkout;
use co_store::{
    order::Subtask,
    roster::{
        Roster,
        Session,
        StartedPrograms,
    },
    store::Store,
};
use std::{
    ffi::{
        OsStr,
        OsString,
    },
    fmt,
    io::{
        self,
        Write,
    },
    path::PathBuf,
    process::ExitCode,
    time::Duration,
};

use crate::{
    CO_STORE,
    COMPANY_TASKS,
    Checked,
    Command,
    Context,
    cmd::hook::{
        lines::Lines,
        post::Conversation,
    },
};
use filtered::Filtered as _;
use outbox::Outbox;

/// What a member reads whose message or mark ended a question's ask, but not the question.
struct StaysOpen(QuestionId);

impl fmt::Display for StaysOpen {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{0} stays open: `co answer {0}` ends it", self.0)
    }
}

/// `msg`: the company's messages.
#[derive(Debug, Subcommand)]
pub enum MsgArgs {
    /// The company's messages: send to a session, a role or the manager; read; wait.
    #[command(subcommand, name = "msg")]
    Msg(Box<Msg>),
}

impl Command for MsgArgs {
    fn queue(&self) -> QueueCheck {
        match self {
            MsgArgs::Msg(msg) => msg.queue(),
        }
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        _checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        match self {
            MsgArgs::Msg(msg) => {
                let desk = Desk::of(ctx.company.env(), ctx.company.build())?;
                let company = &ctx.company;
                let github =
                    || company.github().map(|gh| Box::new(gh) as Box<dyn GitHub>);
                let merges = || {
                    company
                        .config()
                        .map(|config| config.approvals.merge.clone())
                };
                let places = |pr: &PullRequestRef, head: &Sha| {
                    let github = company.github()?;
                    let mut co = company.reviewing()?;
                    Ok(co.empty_places(&github, pr, head)?)
                };
                let way = |pr: &PullRequestRef, sha: &Sha| {
                    let github = company.github()?;
                    Ok(company.reviewing()?.way(&github, pr, sha)?)
                };
                let rows = |said: Option<Subtask>, acts: &[AskedAct], text: &str| {
                    Ok(company.reviewing()?.asked_row(said, acts, text)?)
                };
                let daemon = desk.daemon()?;
                let from = MergeFolder {
                    folder: Checkout::on_disk("."),
                    company: Checkout::on_disk(company.build().checkout()),
                };
                let to = match msg.as_ref() {
                    Msg::Send(send) if send.asks_anew() => Some(send.to.clone()),
                    _ => None,
                };
                let conversation = Session::from_env(company.env(), None)
                    .ok()
                    .and_then(|session| session.claude?.parse().ok());
                let request = match msg.as_ref() {
                    Msg::Send(send) => send.to_request(),
                    _ => None,
                };
                let all = match request {
                    Some(pr) => company.reviewing()?.all_on_design(&pr)?,
                    None => Vec::new(),
                };
                let mail = &mut Mail {
                    daemon: &daemon,
                    github: &github,
                    merges: &merges,
                    way: &way,
                    from: &from,
                    places: &places,
                    rows: &rows,
                    outbox: &|| company.outbox(),
                    home: &desk.home,
                    session: &desk.session,
                    conversation,
                    filtered: company.has_hooks() && io::stdout().filtered(),
                    out: &mut *ctx.out,
                };
                let code = match *msg {
                    Msg::Send(send) if !all.is_empty() => send.run_for(&all, mail)?,
                    msg => msg.run(mail)?,
                };
                if let Some(to) = to {
                    // The message is sent, whatever the store says.
                    match company.shape_beside(&to) {
                        Ok(said) => ctx.out.print(said)?,
                        Err(error) => {
                            tracing::warn!(%error, "co msg send: whether a row's shape was meant is not known");
                        }
                    }
                }
                Ok(code)
            }
        }
    }
}

impl Company<'_> {
    /// What the caller reads after it asked `to` something; empty where that is no architect.
    fn shape_beside(&self, to: &str) -> Result<String, Refusal> {
        let staff = Roster::of(&**self.reader()?)?;
        let member = staff.member(to).or_else(|| staff.by_session(to));
        match to == ARCHITECT || member.is_some_and(|member| member.role == ARCHITECT) {
            true => Ok(self.reviewing()?.asks_beside()?),
            false => Ok(String::new()),
        }
    }

    /// Whether the caller runs in a Claude Code session, whose hooks bring it its unread messages: a member in another
    /// program and a terminal have none.
    pub(crate) fn has_hooks(&self) -> bool {
        self.env().0.contains_key(OsStr::new(CLAUDE_CHILD))
    }
}

/// Where a msg command runs: the store whose daemon serves the mail, the caller's session and its home.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Desk {
    /// The store's folder, whose real path names its daemon's socket.
    pub tasks: PathBuf,
    /// Whether the store is a copy of the company's, whose daemon is under the caller's home.
    pub copy: bool,
    /// The caller's session.
    pub session: CompanySession,
    /// The caller's home: its co command and its wait's record.
    pub home: Home,
}

impl Desk {
    /// The desk `env` names. A plain folder `CO_STORE` names is the store, and the session is the one the
    /// environment names beside it. Else the store is the company's, in the main checkout of `build`, and the session
    /// is the Claude Code process above, which a command cannot pose as by setting its variables. The home is `HOME`,
    /// else the user database's.
    pub fn of(env: &Env, build: &Build) -> Result<Desk, Refusal> {
        let var =
            |key: &str| env.0.get(OsStr::new(key)).filter(|value| !value.is_empty());
        let copy = Desk::copy(env);
        let tasks = Desk::tasks(env, build)?;
        let session = match copy {
            Some(_) => Session::from_env(env, None)?,
            None => {
                let user = Company::user_home()?;
                let state = user.state_dir(&StoreId::of(&tasks)?);
                Session::of_process(&user, Some(StartedPrograms::of(&state)))?
            }
        };
        let session = session.id.parse::<CompanySession>()?;
        let home = match var("HOME") {
            Some(home) => Home::at(home),
            None => Company::user_home()?,
        };
        Ok(Desk {
            tasks,
            copy: copy.is_some(),
            session,
            home,
        })
    }

    /// The store's folder: the plain one `CO_STORE` names, else the company's in the main checkout of `build`.
    pub fn tasks(env: &Env, build: &Build) -> Result<PathBuf, Refusal> {
        if let Some(copy) = Desk::copy(env) {
            return Ok(PathBuf::from(copy));
        }
        Desk::renamed(env)?;
        Company::serves_one()?;
        Ok(Store::company_folder(&Company::main_checkout_of(build)?))
    }

    /// The folder `CO_STORE` names; none where it is unset or empty.
    pub(crate) fn copy(env: &Env) -> Option<&OsString> {
        env.0
            .get(OsStr::new(CO_STORE))
            .filter(|value| !value.is_empty())
    }

    /// Refuses an environment that names its copy in `COMPANY_TASKS`, asked where `CO_STORE` names none: the command
    /// would write to the company's store.
    pub(crate) fn renamed(env: &Env) -> Result<(), Refusal> {
        match env
            .0
            .get(OsStr::new(COMPANY_TASKS))
            .filter(|value| !value.is_empty())
        {
            Some(_) => Err(Refusal::new(format!(
                "{COMPANY_TASKS} is not read: name the copy in {CO_STORE}"
            ))),
            None => Ok(()),
        }
    }

    /// The store's daemon, at the socket [`Socket::of`] names for it.
    pub fn daemon(&self) -> Result<Socket, Refusal> {
        let kind = match self.copy {
            true => StoreKind::Copy(&self.home),
            false => StoreKind::Company,
        };
        Ok(Socket::of(&StoreId::of(&self.tasks)?, kind)?)
    }
}

/// How long a send, an inbox read or a mark waits for the daemon's answer.
pub const ANSWER: Duration = Duration::from_secs(10);

/// `co msg send`, `inbox`, `unread`, `show`, `list`, `read` and `wait`: the company's messages, asked of the co daemon.
#[derive(Debug, Subcommand)]
pub enum Msg {
    /// Send a message; it waits in the log until the recipient reads it, and until answered it is an ask.
    Send(Send),
    /// Print this session's unread messages and mark them read.
    Inbox(Inbox),
    /// Print the prompt that sends this session to its unread messages; marks nothing.
    Unread(Unread),
    /// Print one message this session sent or received.
    Show(Show),
    /// Find this session's own messages, sent and received, by member, time or word: a line each; marks nothing.
    #[command(aliases = ["log", "search"])]
    List(List),
    /// What a mod that delivers prompts the session with, as JSON: the unread messages it carries, its text and the reminder that names
    /// them, or the seconds left in this member's quiet window; marks nothing.
    Prompt(Prompt),
    /// What became of a shortening that `co msg prompt --clears` asked the mod for; the daemon logs it.
    Shortened(ShortenedArgs),
    /// What stands beside the summary of this conversation, for a mod that answers its compaction: the review that is open in it, as JSON.
    Relaid(RelaidArgs),
    /// Mark these unread messages read: the session's own, once it acted on what a mod delivered.
    Read(MarkRead),
    /// Run in the background: exits when this session has unread messages.
    Wait(Wait),
    /// Hand one of your asks on to a team lead or the manager, as a new ask in their queue.
    Hand(Hand),
    /// Park one of your asks until something that `co` sees come returns it to your queue: an answer, a pull request's merge or
    /// close, a row, a release or a run.
    Park(Park),
    /// Say only that you have a message: it ends the ask, and its sender finds it in `co next`, with no message.
    Taken(Take),
    /// A manager's switch of the ask gate: while on, each new ask keeps its member's turn from ending until resolved.
    Gate(GateSwitch),
}

/// Opens GitHub for a command that reads it.
pub type Opener<'a> = dyn Fn() -> Result<Box<dyn GitHub>, Refusal> + 'a;

/// Reads the merge table of approvals.toml, only where a subcommand needs it.
pub type Merges<'a> = dyn Fn() -> Result<MergeTable, Refusal> + 'a;

/// Reads how a pull request merges at the commit that its merge line names.
pub type Ways<'a> = dyn Fn(&PullRequestRef, &Sha) -> Result<MergeWay, Refusal> + 'a;

/// Reads the review groups a pull request still needs at a commit, its author's own approve left out; none while no
/// approve counts there.
pub type EmptyPlaces<'a> =
    dyn Fn(&PullRequestRef, &Sha) -> Result<Option<Vec<Group>>, Refusal> + 'a;

/// Reads which row of the sender's an ask is about: the one it names, else what the text tells.
pub type AskedRows<'a> =
    dyn Fn(Option<Subtask>, &[AskedAct], &str) -> Result<AskedRow, Refusal> + 'a;

/// What a msg command asks and where it prints.
pub struct Mail<'a> {
    /// The co daemon.
    pub daemon: &'a dyn Daemon,
    /// Opens GitHub, which a merge line reads for the main commit its head was tested on and the files it changes.
    pub github: &'a Opener<'a>,
    /// Reads the test runs a merge line should name.
    pub merges: &'a Merges<'a>,
    /// Reads how a merge line's pull request merges, which the line quotes.
    pub way: &'a Ways<'a>,
    /// Reads the settings files a merge line's pull request changes.
    pub from: &'a MergeFolder,
    /// Reads the reviews a merge line's pull request lacks.
    pub places: &'a EmptyPlaces<'a>,
    /// Reads which row of the sender's an ask is about.
    pub rows: &'a AskedRows<'a>,
    /// Opens what a member's files go out from.
    pub outbox: &'a dyn Fn() -> Result<Outbox, Refusal>,
    /// The member's home: its co command and its wait's record.
    pub home: &'a Home,
    /// The caller's session.
    pub session: &'a CompanySession,
    /// The conversation whose call this is; none in a terminal.
    pub conversation: Option<Conversation>,
    /// Whether a filter may drop some of what is printed before the caller sees it.
    pub filtered: bool,
    /// Standard output, or the buffer of a caller that runs the command in-process.
    pub out: &'a mut dyn Output,
}

impl Mail<'_> {
    /// Notes that this call marked `ids` read, so that the hook that hears of its end names those the conversation did not
    /// see. They are read already: a note that fails is logged.
    fn note_read(&self, ids: &[MessageId]) {
        if let Some(conversation) = &self.conversation
            && !ids.is_empty()
            && let Err(error) = Lines::of(self.home).note_read(conversation, ids)
        {
            tracing::warn!(%error, "co msg: which messages this call read is not noted");
        }
    }
}

impl Msg {
    /// How it meets the caller's queue.
    pub fn queue(&self) -> QueueCheck {
        match self {
            Msg::Send(send) => send.queue(),
            Msg::Inbox(inbox) => inbox.queue(),
            Msg::Unread(unread) => unread.queue(),
            Msg::Show(show) => show.queue(),
            Msg::List(list) => list.queue(),
            Msg::Prompt(prompt) => prompt.queue(),
            Msg::Shortened(shortened) => shortened.queue(),
            Msg::Relaid(relaid) => relaid.queue(),
            Msg::Read(read) => read.queue(),
            Msg::Wait(wait) => wait.queue(),
            Msg::Hand(hand) => hand.queue(),
            Msg::Park(park) => park.queue(),
            Msg::Taken(take) => take.queue(),
            Msg::Gate(gate) => gate.queue(),
        }
    }

    /// Runs it, to the exit code it ends with.
    pub fn run(self, mail: &mut Mail<'_>) -> Result<ExitCode, Refusal> {
        match self {
            Msg::Send(send) => send.run(mail),
            Msg::Inbox(inbox) => inbox.run(mail),
            Msg::Unread(unread) => unread.run(mail),
            Msg::Show(show) => show.run(mail),
            Msg::List(list) => list.run(mail),
            Msg::Prompt(prompt) => prompt.run(mail),
            Msg::Shortened(shortened) => shortened.run(mail),
            Msg::Relaid(relaid) => relaid.run(mail),
            Msg::Read(read) => read.run(mail),
            Msg::Wait(wait) => wait.run(mail),
            Msg::Hand(hand) => hand.run(mail),
            Msg::Park(park) => park.run(mail),
            Msg::Taken(take) => take.run(mail),
            Msg::Gate(gate) => gate.run(mail),
        }
    }
}

/// A command's output, printed whole or refused.
pub(crate) trait Print {
    /// Writes `text` and flushes it.
    fn print(&mut self, text: impl fmt::Display) -> Result<(), Refusal>;
}

impl<W: Write + ?Sized> Print for W {
    fn print(&mut self, text: impl fmt::Display) -> Result<(), Refusal> {
        write!(self, "{text}")
            .and_then(|()| self.flush())
            .map_err(|e| Refusal::new(format!("cannot write the output: {e}")))
    }
}
