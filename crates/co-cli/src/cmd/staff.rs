//! `staff`, `harness` and `join`: members and their sessions.

mod last_turn;
pub(crate) mod manager;
pub mod overview;
mod rest_end;

use clap::{
    ArgGroup,
    Args,
    Subcommand,
    ValueEnum,
};
use co_adapters::{
    Vendor,
    config::HarnessToml,
};
use co_core::{
    At,
    Build,
    Clock,
    CompanySession,
    ConfigError,
    DecisionId,
    DoingRoute,
    Home,
    HookRoom,
    LauncherRecord,
    MANAGER,
    MemberName,
    PlanLimit,
    Refusal,
    SessionRecords,
    Sha,
    StaffList,
    StaffRoute,
    StaffRow,
    StoreJson,
    TEAM_LEAD,
    TaskId,
    WordId,
    company::OWNER,
    daemon::{
        self,
        Daemon,
        Unanswered,
    },
};
use co_ledger::decisions::{
    Ledger,
    Moment,
};
use co_messages::{
    envelope::{
        Delivery,
        HeldRoute,
        Outgoing,
        PromptRoute,
        SendRoute,
        StandsRoute,
        Told,
    },
    msg::{
        asleep::HandsRoute,
        decisions::{
            DecisionsAsk,
            DecisionsRoute,
        },
    },
    queue::{
        Item,
        QueueCheck,
        Stop,
    },
    word::{
        NoQuote,
        Said,
        ShowRoute,
    },
};
use co_roles::roles::TaskPin;
use co_session::{
    course::Assigned,
    prompt::Prompted,
    session::{
        SessionId,
        SessionIdError,
    },
    transcript::Transcript,
};
use co_staff::{
    card::{
        Card,
        Hears,
        Pinned,
    },
    doorbell::Doorbell,
    harness::launcher::{
        Exit,
        Launch,
        Mail,
        Timing,
        Unread,
    },
    wake::{
        BESIDE,
        WAKE,
    },
    wakes::Wakes,
};
use co_store::{
    action::{
        ChatsRoute,
        InChat,
    },
    called::called,
    raised::{
        TaskQuestions,
        TellsQuestions as _,
    },
    roster::{
        Began,
        CLAUDE,
        Change,
        Directory,
        Except,
        Hire,
        Proof,
        Quieted,
        Resizing,
        Roster,
        Session,
        Sizes,
    },
    stamp::UtcDay as _,
    store::{
        ReadStore,
        Store,
    },
    task::Tasks as _,
};
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};
use std::{
    collections::BTreeMap,
    ffi::OsStr,
    fmt,
    io::{
        self,
        IsTerminal,
        Read as _,
    },
    path::Path,
    process::ExitCode,
    sync::Arc,
};

use crate::{
    Checked,
    Command as CliCommand,
    Company,
    Context,
    cmd::{
        daemon::{
            hearing::StoreHearing,
            staffed::ByRole,
        },
        env_file::{
            EnvFile,
            StartLine,
        },
        hook::{
            lines::Lines,
            post::GAP,
        },
        msg::{
            ANSWER,
            BodyFile,
            Print,
            Sent,
        },
        staff::{
            last_turn::LastTurn,
            manager::ManagerCard,
            overview::{
                Overview,
                OverviewArgs,
                OverviewRoute,
                Part,
                RequestsRoute,
            },
            rest_end::BackAtWork,
        },
    },
    main_head::MainHead,
    unwound::Unwound,
};

/// `staff`, `harness` and `join`: members and their sessions.
#[derive(Debug, Subcommand)]
pub enum StaffArgs {
    /// the standing staff
    #[command(subcommand)]
    Staff(StaffCommand),
    /// a harness member's launcher
    #[command(subcommand)]
    Harness(HarnessCommand),
}

/// `co harness`: a harness member's launcher.
#[derive(Debug, Subcommand)]
pub enum HarnessCommand {
    /// keep the member's vendor CLI running and summon it to its messages (its launchd job)
    Run(RunArgs),
    /// each harness member's plan limits, as its launcher last read them
    Usage(UsageArgs),
}

/// `co harness usage`.
#[derive(Debug, Args)]
pub struct UsageArgs {
    /// as JSON, the shape a program that watches the plans' limits reads
    #[arg(long)]
    pub json: bool,
}

/// A harness member's plan limits as its launcher last read them; `at` is none before the first read.
#[derive(Serialize)]
struct HarnessUsage<'a> {
    member: &'a str,
    vendor: &'static str,
    at: Option<Timestamp>,
    limits: Vec<PlanLimit>,
}

impl HarnessUsage<'_> {
    /// One line: the member, its plan, and each limit's share used and reset.
    fn line(&self) -> String {
        let Some(at) = self.at else {
            return format!("{} ({}): no usage read yet", self.member, self.vendor);
        };
        let limits: Vec<String> = self
            .limits
            .iter()
            .map(|limit| {
                let reset = limit
                    .reset
                    .map(|reset| format!(", resets {reset}"))
                    .unwrap_or_default();
                let named = [limit.group.as_str(), &limit.window.to_string()].join(" ");
                format!("{} {:.0}%{reset}", named.trim(), limit.used * 100.0)
            })
            .collect();
        format!(
            "{} ({}) at {at}: {}",
            self.member,
            self.vendor,
            limits.join("; ")
        )
    }
}

/// `co harness run`.
#[derive(Debug, Args)]
pub struct RunArgs {
    /// the harness member, by its name on the staff
    pub member: String,
}

/// `co staff`: the standing staff.
#[derive(Debug, Subcommand)]
pub enum StaffCommand {
    /// this member's role card and standing loop
    Card(CardArgs),
    /// what goes on now, on one page: who works on what, the open requests, the holds, your promises, the next rows and
    /// the asks that wait on you
    Overview(OverviewArgs),
    /// each member: role, state and queue
    List(ListArgs),
    /// put a session on the staff, under a name and a role (manager)
    Hire(HireArgs),
    /// take a member off the staff (manager)
    Fire(FireArgs),
    /// give a member another persona, which its card shows from its next start on (manager)
    Persona(PersonaArgs),
    /// stop all work on the owner's words (manager)
    Hold(HoldArgs),
    /// let rows go on beside those that the standing stop lets go on, on the owner's words (manager)
    Let(LetArgs),
    /// end the hold, or a person's stops of members, on the owner's words (manager)
    Lift(LiftArgs),
    /// make this machine's builds slow, or fast again whoever slowed them (manager)
    Quiet(QuietArgs),
    /// put a member to rest, or end its rest: at rest it gets no look, row, review or reminder of a later look, and
    /// its rows wait (manager or team lead)
    Rest(RestArgs),
    /// make the company one of its sizes: so many members of each role take work, the others rest once their requests are
    /// done and they owe no answer; without a name, the sizes (manager or team lead)
    Size(SizeArgs),
}

/// `co staff list`.
#[derive(Debug, Args)]
pub struct ListArgs {
    /// each member's session, name, role, hire time, state, unread count, and the action of its chat with what that waits
    /// for, as JSON; in the caller's own row also what its chat is to run on, and whether its last call ran on something else
    #[arg(long)]
    pub json: bool,
}

/// The staff list as `co staff list --json` prints it.
#[derive(Serialize)]
struct WithChats {
    v: u32,
    staff: Vec<WithChat>,
}

/// A member with what its chat holds.
#[derive(Serialize)]
struct WithChat {
    #[serde(flatten)]
    member: StaffRow,
    /// The action of its chat, in a few words; left out where no chat of it holds one.
    #[serde(skip_serializing_if = "Option::is_none")]
    action: Option<String>,
    /// What that waits for; left out where the move is the member's.
    #[serde(skip_serializing_if = "Option::is_none")]
    waits: Option<String>,
    /// In the caller's own row: what its chat is to run on.
    #[serde(skip_serializing_if = "Option::is_none")]
    runs_on: Option<RunsOn>,
}

/// What a chat is to run on.
#[derive(Serialize)]
struct RunsOn {
    #[serde(flatten)]
    assigned: Assigned,
    /// Whether its last call ran on something else.
    astray: bool,
}

/// Why nobody knows what the caller's chat is to run on.
#[derive(Debug, thiserror::Error)]
enum Unknown {
    /// The company's settings of the roles do not read.
    #[error(transparent)]
    Roles(#[from] ConfigError),
    /// The caller's conversation, or the store that knows it, does not read.
    #[error(transparent)]
    Caller(#[from] Refusal),
    /// The conversation's id names no transcript.
    #[error(transparent)]
    Id(#[from] SessionIdError),
    /// The transcript does not read.
    #[error(transparent)]
    Transcript(#[from] io::Error),
}

impl WithChats {
    /// `list` with what `chats` tells, by session, and what the chat of the caller's session `runs_on`.
    fn of(
        list: StaffList,
        chats: &BTreeMap<String, InChat>,
        mut runs_on: Option<(String, RunsOn)>,
    ) -> WithChats {
        let staff = list.staff.into_iter().map(|member| {
            let chat = chats.get(&member.session);
            WithChat {
                runs_on: runs_on
                    .take_if(|(session, _)| *session == member.session)
                    .map(|(_, runs_on)| runs_on),
                action: chat.map(|chat| chat.action.act.short()),
                waits: chat.and_then(|chat| chat.waits.clone()),
                member,
            }
        });
        WithChats {
            v: list.v,
            staff: staff.collect(),
        }
    }

    fn to_json(&self) -> Result<String, serde_json::Error> {
        StoreJson { ascii: false }.write(self)
    }
}

impl Company<'_> {
    /// The caller's session with what its chat is to run on; none for a caller outside a session, one that `list` does not
    /// hold, and one that [`ByRole::assigned`] gives nothing. A conversation without a call yet strays from nothing.
    fn runs_on(&self, list: &StaffList) -> Result<Option<(String, RunsOn)>, Unknown> {
        let Ok(Session { id: session, .. }) = self.session() else {
            return Ok(None);
        };
        let Some(member) = list.staff.iter().find(|row| row.session == *session) else {
            return Ok(None);
        };
        let store = self.reader()?;
        let roster = store.roster().map_err(Refusal::from)?;
        let roles = ByRole::of(self.build())?;
        let Some(assigned) = roles.assigned(&roster, session, &member.role) else {
            return Ok(None);
        };
        let transcript = match self.conversation(store)? {
            Some(conversation) => {
                let id: SessionId = conversation.parse()?;
                let projects = self.home()?.claude_projects();
                Transcript::of_session(&projects, &id)?
            }
            None => None,
        };
        let last = transcript.map(|transcript| transcript.last_on());
        let last = last.transpose()?.flatten();
        let astray = last.is_some_and(|on| !assigned.is(&on));
        Ok(Some((session.clone(), RunsOn { assigned, astray })))
    }
}

impl CliCommand for StaffArgs {
    fn queue(&self) -> QueueCheck {
        match self {
            // Every member reads its card at session start, whatever waits in its queue.
            // At a session's start it writes which conversation began.
            StaffArgs::Staff(StaffCommand::Card(card)) if card.hook => {
                QueueCheck::Resolve
            }
            StaffArgs::Staff(StaffCommand::Card(_)) => QueueCheck::Read,
            StaffArgs::Staff(StaffCommand::List(_) | StaffCommand::Overview(_)) => {
                QueueCheck::Read
            }
            StaffArgs::Staff(
                StaffCommand::Hire(_)
                | StaffCommand::Fire(_)
                | StaffCommand::Persona(_)
                | StaffCommand::Quiet(_)
                | StaffCommand::Rest(_)
                | StaffCommand::Size(_),
            ) => QueueCheck::Forward,
            // The owner's hold and its lift run whatever waits in the manager's queue.
            StaffArgs::Staff(
                StaffCommand::Hold(_) | StaffCommand::Let(_) | StaffCommand::Lift(_),
            ) => QueueCheck::Stop(Stop::Hold),
            // The launcher summons its member to whatever waits in the member's queue.
            StaffArgs::Harness(HarnessCommand::Run(_)) => QueueCheck::Read,
            // A program that watches the plans reads the limits whatever waits in a queue.
            StaffArgs::Harness(HarnessCommand::Usage(_)) => QueueCheck::Read,
        }
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        match self {
            StaffArgs::Staff(StaffCommand::List(list)) => {
                let staff =
                    daemon::ask::<StaffRoute>(ctx.company.daemon()?, &(), ANSWER)?;
                let printed = if list.json {
                    let chats =
                        daemon::ask::<ChatsRoute>(ctx.company.daemon()?, &(), ANSWER)
                            .unwrap_or_else(|error| {
                                tracing::warn!(%error, "co staff list: what each chat holds did not read, so the list says nothing of it");
                                BTreeMap::new()
                            });
                    let runs_on = ctx.company.runs_on(&staff).unwrap_or_else(|error| {
                        tracing::warn!(%error, "co staff list: what the caller's chat is to run on did not read, so the list says nothing of it");
                        None
                    });
                    WithChats::of(staff, &chats, runs_on)
                        .to_json()
                        .map_err(|e| Refusal::new(format!("co staff list: {e}")))?
                        + "\n"
                } else {
                    let names = ctx.company.build().role_names();
                    let names =
                        names.map_err(|e| Refusal::new(format!("co staff list: {e}")))?;
                    let doing =
                        daemon::ask::<DoingRoute>(ctx.company.daemon()?, &(), ANSWER)
                            .unwrap_or_else(|error| {
                                tracing::warn!(%error, "co staff list: what each member has to do did not read, so the list says nothing of it");
                                BTreeMap::new()
                            });
                    staff.table(&names, &doing)
                };
                ctx.out
                    .write_all(printed.as_bytes())
                    .map_err(|e| Refusal::new(format!("co staff list: {e}")))?;
                Ok(ExitCode::SUCCESS)
            }
            StaffArgs::Staff(StaffCommand::Overview(overview)) => overview.run(ctx),
            StaffArgs::Harness(HarnessCommand::Run(run)) => run.run(ctx),
            StaffArgs::Harness(HarnessCommand::Usage(usage)) => usage.run(ctx),
            StaffArgs::Staff(StaffCommand::Card(card)) => {
                let company = &ctx.company;
                let home = company.records_home()?;
                // Under `$HOME`, where `co hook post` reads the marks; the records home can be the user database's.
                let lines = Lines::of(company.home()?);
                let main = company.main_checkout()?;
                let input = card
                    .hook
                    .then(StartInput::read)
                    .flatten()
                    .unwrap_or_default();
                let start = match card.hook {
                    true => input.start(company, &checked)?,
                    false => Start::Same,
                };
                let desk = Desk {
                    store: company.reader()?,
                    session: company.session()?,
                    build: company.build(),
                    home: &home,
                    in_wake: company.env().0.contains_key(OsStr::new(WAKE)),
                    doorbell: &Doorbell::of(&home),
                    stands: company,
                    start,
                    began_empty: input.source.empty() == Some(true)
                        && company.nested().is_ok_and(|nested| !nested),
                };
                let co = card
                    .co
                    .clone()
                    .unwrap_or_else(|| home.co().to_string_lossy().into_owned());
                let read =
                    card.text(&desk, &co, |role| company.role_card(&main, role))?;
                // Standard output may be closed: a SessionStart hook's reader can be gone.
                ctx.out.write_all(read.text.as_bytes()).ok();
                if card.hook
                    && read.standing
                    && let Some(env_file) = EnvFile::of(company.env())
                    && let Err(why) = company.starts(env_file, StartLine::Nonomatch)
                {
                    writeln!(
                        ctx.out,
                        "co staff card: zsh ends a command at a pattern that matches no file, so quote it: {why}"
                    )
                    .ok();
                }
                if card.hook
                    && let Some(conversation) = input.session_id
                    && let Err(error) = match input.source {
                        Source::Resume => {
                            lines.resume(&conversation, read.role.as_deref())
                        }
                        _ => lines.renew(&conversation, read.role.as_deref()),
                    }
                {
                    tracing::warn!(%error, "co staff card: the conversation keeps the marks of its lines");
                }
                Ok(ExitCode::SUCCESS)
            }
            StaffArgs::Staff(StaffCommand::Hire(hire)) => hire.run(ctx, &checked),
            StaffArgs::Staff(StaffCommand::Fire(fire)) => fire.run(ctx, &checked),
            StaffArgs::Staff(StaffCommand::Persona(persona)) => {
                persona.run(ctx, &checked)
            }
            StaffArgs::Staff(StaffCommand::Quiet(quiet)) => quiet.run(ctx, &checked),
            StaffArgs::Staff(StaffCommand::Rest(rest)) => rest.run(ctx, &checked),
            StaffArgs::Staff(StaffCommand::Size(size)) => size.run(ctx, &checked),
            StaffArgs::Staff(StaffCommand::Hold(hold)) => {
                let words = {
                    // Words that let rows go on are read as a lift's: a line to one member never loosens the stop of all.
                    match hold.except.is_empty() {
                        true => Words::of(
                            ctx,
                            &checked,
                            hold.words.given()?,
                            HOLDING,
                            Said::quote,
                        )?,
                        false => Words::of(
                            ctx,
                            &checked,
                            hold.words.given()?,
                            HOLDING_BUT,
                            Said::lifts,
                        )?,
                    }
                };
                let except = words.excepted("--except ", &hold.except)?;
                let held = words.change(HOLD, |roster, proof, now| {
                    roster.hold(proof, except.clone(), now)
                });
                let held = held.map(|hold| hold.to_string());
                let told = words.tell(ctx);
                Words::print(ctx, held, told)
            }
            StaffArgs::Staff(StaffCommand::Let(letting)) => {
                let words =
                    Words::of(ctx, &checked, letting.given()?, LETTING, Said::lifts)?;
                let rows = words.excepted("", letting.rows()?)?;
                let let_go = words.change(LET, |roster, proof, now| {
                    roster.let_go(proof, rows.clone(), now)
                });
                let told = words.tell(ctx);
                let named = letting.rows.join(", ");
                Words::print(ctx, let_go.map(|_| format!("{named} goes on")), told)
            }
            StaffArgs::Staff(StaffCommand::Lift(lift)) if lift.members.is_empty() => {
                let words =
                    Words::of(ctx, &checked, lift.words.given()?, LIFTING, Said::lifts)?;
                let lifted = words.change(LIFT, Roster::lift);
                let told = words.tell(ctx);
                Words::print(ctx, lifted.map(|_| "lifted".to_owned()), told)
            }
            StaffArgs::Staff(StaffCommand::Lift(lift)) => {
                let words = Words::of(
                    ctx,
                    &checked,
                    lift.words.given()?,
                    LIFTING_STOPS,
                    Said::lifts,
                )?;
                let stops = words.stops(&lift.members)?;
                words.change(LIFT, |roster, proof, now| {
                    roster.lift_stops(proof, &stops, now)
                })?;
                let line = format!(
                    "lifted the stop of {}: message their sessions in the app, for nothing else starts a turn there\n",
                    lift.members.join(", ")
                );
                ctx.out.print(line)?;
                Ok(ExitCode::SUCCESS)
            }
        }
    }
}

impl Company<'_> {
    /// The card of `role` at the head of the main branch of `main`, the company's checkout.
    fn role_card(&self, main: &Path, role: &str) -> Result<Pinned, Refusal> {
        let pin = MainHead::of(self.env(), main).pin()?;
        let commit: Result<Sha, _> = pin.parse();
        let file = commit
            .ok()
            .map(|commit| TaskPin::new(main, &commit).card(role));
        Ok(Pinned {
            file: file.filter(|file| file.is_file()),
            pin,
        })
    }

    /// The members of `store` and the one this session runs as; refused when it manages nothing: `what` belongs to
    /// the manager.
    fn managing(
        &self,
        store: &ReadStore,
        what: &str,
    ) -> Result<(Directory, String), Refusal> {
        self.seated(store, &[MANAGER], what)
    }

    /// The members of `store` and the one this session runs as; refused unless it holds one of `roles`: `what` belongs
    /// to them.
    pub(crate) fn seated(
        &self,
        store: &ReadStore,
        roles: &[&str],
        what: &str,
    ) -> Result<(Directory, String), Refusal> {
        let session = self.session()?;
        let directory = Directory::load(store)?;
        let me = directory
            .member(session)
            .filter(|me| directory.held_by(me).any(|role| roles.contains(&role)))
            .ok_or_else(|| {
                let seats: Vec<String> =
                    roles.iter().map(|role| called(role).to_string()).collect();
                Refusal::new(format!("{what} to the {}", seats.join(" or the ")))
            })?
            .to_owned();
        Ok((directory, me))
    }

    /// Refused when `text` holds a credential, since the staff log is pushed; `holds` begins the refusal, such as
    /// "the words hold".
    fn loggable(&self, text: &str, holds: &str) -> Result<(), Refusal> {
        match self.config()?.approvals.secret(text) {
            Some(found) => Err(Refusal::new(format!(
                "{holds} a credential ({found}); the staff log is pushed to the tasks branch."
            ))),
            None => Ok(()),
        }
    }
}

/// The staff log's kind of a hire's line, of a fire's and of a persona's.
pub(crate) const HIRE: &str = "hire";
const FIRE: &str = "fire";
const PERSONA: &str = "persona";
/// Who may change the staff log on the owner's words, and what a refusal says belongs to them.
#[derive(Clone, Copy)]
struct Seat {
    /// The roles that may.
    roles: &'static [&'static str],
    /// What belongs to them.
    what: &'static str,
    /// Whether a member who manages nothing needs a word from the owner's page: words typed in a member's own session
    /// may be meant for its own work, which never ends or loosens the stop of all.
    paged: bool,
}

/// The owner's stop of all work, held and lifted by a manager or a team lead.
const HOLDING: Seat = Seat {
    roles: &[MANAGER, TEAM_LEAD],
    what: "a hold belongs",
    paged: false,
};
/// A hold that lets rows go on, which may loosen the standing one.
const HOLDING_BUT: Seat = Seat {
    roles: &[MANAGER, TEAM_LEAD],
    what: "a hold belongs",
    paged: true,
};
/// Rows that go on beside the others, chosen by the manager.
const LETTING: Seat = Seat {
    roles: &[MANAGER],
    what: "which work goes on under the hold belongs",
    paged: false,
};
const LIFTING: Seat = Seat {
    roles: &[MANAGER, TEAM_LEAD],
    what: "a lift belongs",
    paged: true,
};
/// The stop of named members, lifted by the manager.
const LIFTING_STOPS: Seat = Seat {
    roles: &[MANAGER],
    what: "a lift belongs",
    paged: false,
};
/// The staff log's kind of a hold's line, of one that lets rows go on under it, and of a lift's.
const HOLD: &str = "hold";
const LET: &str = "let";
const LIFT: &str = "lift";
/// The staff log's kind of a conversation that began.
const BEGAN: &str = "began";
/// The staff log's kind of a line on how the builds go.
const QUIET: &str = "quiet";
/// The staff log's kind of a line on a member's rest.
const REST: &str = "rest";
/// The staff log's kind of the lines that make the company another size.
const SIZE: &str = "size";

/// `co staff quiet`: how this machine's builds go.
#[derive(Debug, Args)]
pub struct QuietArgs {
    /// on: one build at a time, slowly; off: full speed
    #[arg(value_enum)]
    pub to: Pace,
}

/// How this machine's builds go.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum Pace {
    /// One at a time, slowly.
    On,
    /// At full speed.
    Off,
}

impl QuietArgs {
    /// Writes it to the staff log, which the watcher keeps the builds' file by.
    fn run(
        self,
        ctx: &mut Context<'_>,
        checked: &Checked<StaffArgs>,
    ) -> Result<ExitCode, Refusal> {
        let company = &ctx.company;
        let store = company.store(checked)?;
        company.managing(store, "how the builds go belongs")?;
        let quieted = Quieted {
            at: company.now().into(),
            on: self.to == Pace::On,
            by: MANAGER.to_owned(),
            word: None,
        };
        store.write(|write| write.add_rows(&[Change::Quiet(quieted.clone())], QUIET))?;
        ctx.out.print(match self.to {
            Pace::On => "this machine builds one thing at a time, slowly\n",
            Pace::Off => "this machine builds at full speed\n",
        })?;
        Ok(ExitCode::SUCCESS)
    }
}

/// `co staff rest`: puts a member to rest, or ends its rest.
#[derive(Debug, Args)]
#[command(group(ArgGroup::new("turn").required(true).args(["because", "end"])))]
pub struct RestArgs {
    /// the member's name on the staff
    pub name: String,
    /// why it rests, which `co staff list` shows
    #[arg(long, value_name = "WHY")]
    pub because: Option<String>,
    /// end its rest: it gets work again
    #[arg(long)]
    pub end: bool,
}

impl RestArgs {
    /// Writes the rest, or its end, to the staff log.
    fn run(
        self,
        ctx: &mut Context<'_>,
        checked: &Checked<StaffArgs>,
    ) -> Result<ExitCode, Refusal> {
        let company = &ctx.company;
        let store = company.store(checked)?;
        let (_, me) =
            company.seated(store, &[MANAGER, TEAM_LEAD], "a member's rest belongs")?;
        let RestArgs { name, because, .. } = &self;
        if let Some(why) = because {
            company.loggable(why, "the words hold")?;
        }
        let limits = company.build().limits()?;
        let line = |roster: &Roster, now| match because {
            Some(why) => roster.put_to_rest(name, &me, why, (now, &limits)),
            None => roster.call(name, &me, now),
        };
        let before = store.reading().roster()?;
        let planned = [line(&before, company.now())?];
        let last_turns = LastTurn::before(&planned, &before, company)?;
        let hands = company.daemon().and_then(|daemon| {
            daemon::ask::<HandsRoute>(daemon, &(), ANSWER).map_err(Refusal::from)
        });
        let (hands, untold) = match hands {
            // The rows say only whom to wake: the rest ends without them.
            Err(error) if because.is_none() => {
                (BTreeMap::new(), Some(BackAtWork::untold(name, &error)))
            }
            hands => (hands?, None),
        };
        let back = BackAtWork::after(&planned, (&before, &hands), &me, company)?;
        let hand = before.member(name).filter(|_| because.is_some());
        let hand = hand.and_then(|member| hands.get(&member.session));
        let rows = hand.map(|hand| hand.waiting_with(name));
        for last_turn in &last_turns {
            last_turn.ask(company)?;
        }
        store.write(|write| {
            let line = line(&Roster::of(write)?, company.now())?;
            Ok::<_, Refusal>(write.add_rows(&[line], REST)?)
        })?;
        ctx.out.print(match because {
            Some(_) => format!(
                "{name} rests once its requests are done and it owes no answer: its messages wait until `co staff rest {name} \
                 --end`\n"
            ),
            None => format!("{name} gets work again\n"),
        })?;
        ctx.out.print(rows.unwrap_or_default())?;
        for last_turn in &last_turns {
            ctx.out.print(last_turn.to_string())?;
        }
        for back in &back {
            ctx.out.print(back.tell(company))?;
        }
        ctx.out.print(untold.unwrap_or_default())?;
        Ok(ExitCode::SUCCESS)
    }
}

/// `co staff size`: how many members of each role take work.
#[derive(Debug, Args)]
pub struct SizeArgs {
    /// the size, one of sizes.toml's; without it, each size with its numbers
    pub name: Option<String>,
    /// a member who stays before all others of its role; may be given again
    #[arg(long, value_name = "MEMBER", requires = "name")]
    pub keep: Vec<String>,
    /// say who would stay and who would rest, and change nothing
    #[arg(long, requires = "name")]
    pub dry_run: bool,
}

impl SizeArgs {
    /// Writes who stays and who rests to the staff log, and prints it.
    fn run(
        self,
        ctx: &mut Context<'_>,
        checked: &Checked<StaffArgs>,
    ) -> Result<ExitCode, Refusal> {
        let SizeArgs {
            name,
            keep,
            dry_run,
        } = self;
        let company = &ctx.company;
        let store = company.store(checked)?;
        let (_, me) =
            company.seated(store, &[MANAGER, TEAM_LEAD], "the company's size belongs")?;
        let sizes = Sizes::of(company.build())?.ok_or_else(|| {
            Refusal::new(format!("no build/{} names a size", Sizes::FILE))
        })?;
        let Some(name) = name else {
            ctx.out.print(sizes.to_string())?;
            return Ok(ExitCode::SUCCESS);
        };
        let hands = daemon::ask::<HandsRoute>(company.daemon()?, &(), ANSWER)?;
        let resizing = Resizing {
            name: &name,
            size: sizes.size(&name)?,
            by: &me,
            keep: &keep.into_iter().collect(),
            limits: &company.build().limits()?,
            hands: &hands,
        };
        let before = store.reading().roster()?;
        let planned = resizing.of(&before)?;
        if dry_run {
            ctx.out.print(planned.to_string())?;
            return Ok(ExitCode::SUCCESS);
        }
        let lines = planned.lines(&me, company.now());
        let last_turns = LastTurn::before(&lines, &before, company)?;
        let back = BackAtWork::after(&lines, (&before, &hands), &me, company)?;
        for last_turn in &last_turns {
            last_turn.ask(company)?;
        }
        let resized = store.write(|write| {
            let resized = resizing.of(&Roster::of(write)?)?;
            write.add_rows(&resized.lines(&me, company.now()), SIZE)?;
            Ok::<_, Refusal>(resized)
        })?;
        ctx.out.print(resized.to_string())?;
        for last_turn in &last_turns {
            ctx.out.print(last_turn.to_string())?;
        }
        for back in &back {
            ctx.out.print(back.tell(company))?;
        }
        Ok(ExitCode::SUCCESS)
    }
}

/// `co staff hire`: puts a session on the staff.
#[derive(Debug, Args)]
pub struct HireArgs {
    /// the member's session id: local_… in the desktop app, a uuid elsewhere
    pub session: String,
    /// its role, one of roles.toml's
    pub role: String,
    /// its name on the staff, which messages to it go to
    #[arg(long)]
    pub name: String,
}

impl HireArgs {
    /// Writes the hire to the staff log and prints the member's next step. A session that manages a task is refused:
    /// once fired it would manage nothing.
    fn run(
        self,
        ctx: &mut Context<'_>,
        checked: &Checked<StaffArgs>,
    ) -> Result<ExitCode, Refusal> {
        let HireArgs {
            session,
            role,
            name,
        } = &self;
        let company = &ctx.company;
        let store = company.store(checked)?;
        let (directory, _) = company.managing(store, "a hire belongs")?;
        if directory.manages(&Session {
            id: session.clone(),
            claude: None,
        }) {
            return Err(Refusal::new(format!(
                "session {session} is a {}'s: hire another session",
                called(MANAGER)
            )));
        }
        let hire = Hire {
            session,
            name,
            role,
            harness: CLAUDE,
        };
        if let Some(holder) = directory.loses(&hire) {
            return Err(Refusal::new(format!(
                "{name} is session {holder} in an open task, whose messages the member would get: give another name"
            )));
        }
        store.write(|write| {
            let hired = Roster::of(write)?.hire(hire, company.build(), company.now())?;
            Ok::<_, Refusal>(write.add_rows(&[hired], HIRE)?)
        })?;
        let co = company.records_home()?.co();
        ctx.out.print(format!(
            "hired {name}, {}, session {session}. In that session, run `{} staff card`: its role and how it works\n",
            called(role),
            co.display()
        ))?;
        Ok(ExitCode::SUCCESS)
    }
}

/// `co staff fire`: takes a member off the staff.
#[derive(Debug, Args)]
pub struct FireArgs {
    /// the member's name on the staff
    pub name: String,
}

impl FireArgs {
    /// Writes the member's leave to the staff log.
    fn run(
        self,
        ctx: &mut Context<'_>,
        checked: &Checked<StaffArgs>,
    ) -> Result<ExitCode, Refusal> {
        let company = &ctx.company;
        let store = company.store(checked)?;
        company.managing(store, "a fire belongs")?;
        store.write(|write| {
            let fired = Roster::of(write)?.fire(&self.name, company.now())?;
            Ok::<_, Refusal>(write.add_rows(&[fired], FIRE)?)
        })?;
        ctx.out.print(format!("{} left the staff\n", self.name))?;
        Ok(ExitCode::SUCCESS)
    }
}

/// `co staff persona`: gives a member another persona.
#[derive(Debug, Args)]
pub struct PersonaArgs {
    /// the member's name on the staff
    pub name: String,
    /// the whole new persona, in place of the one it has; - reads standard input
    #[arg(long)]
    pub body_file: BodyFile,
}

impl PersonaArgs {
    /// Writes the persona to the staff log and prints it with the one it takes the place of. One that holds a
    /// credential is refused, since the log is pushed.
    fn run(
        self,
        ctx: &mut Context<'_>,
        checked: &Checked<StaffArgs>,
    ) -> Result<ExitCode, Refusal> {
        let name = &self.name;
        let company = &ctx.company;
        let store = company.store(checked)?;
        company.managing(store, "a persona belongs")?;
        let body = self.body_file.read()?;
        let text = body.trim();
        if text.is_empty() {
            return Err(Refusal::new("the persona is empty"));
        }
        company.loggable(text, "the persona holds")?;
        let before = store.write(|write| {
            let roster = Roster::of(write)?;
            let member = roster.on_staff(name)?;
            write.add_rows(&[member.revised(text, company.now())], PERSONA)?;
            Ok::<_, Refusal>(member.persona.clone())
        })?;
        let before = match before.as_str() {
            "" => "none",
            before => before,
        };
        ctx.out.print(format!(
            "{name}'s persona was:\n{before}\n\nIt is now, and {name} reads it at its next start:\n{text}\n"
        ))?;
        Ok(ExitCode::SUCCESS)
    }
}

/// `co staff hold`: stops all work on the owner's words, or all but the rows and tasks it excepts.
#[derive(Debug, Args)]
pub struct HoldArgs {
    /// where the owner said it
    #[command(flatten)]
    pub words: SpokenArgs,
    /// what goes on: a row, `T-0001/Row`, or a whole task, `T-0001`, with the rows it gets later; with any, turns run and
    /// only other work waits
    #[arg(long, value_name = "TASK[/ROW]")]
    pub except: Vec<String>,
}

/// `co staff let`: rows go on beside those that the standing hold lets go on.
#[derive(Debug, Args)]
#[command(group(ArgGroup::new("shown").required(true).multiple(false)))]
pub struct LetArgs {
    /// the rows, each `T-0001/Row`
    #[arg(required = true, value_name = "TASK/ROW")]
    pub rows: Vec<String>,
    /// a decision of the owner's, whose words he said after the stop
    #[arg(long, group = "shown")]
    pub decision: Option<DecisionId>,
    /// the whole of the owner's message; - reads standard input
    #[arg(long, group = "shown")]
    pub body_file: Option<BodyFile>,
    /// the owner's word from the page, W-…, as this Mac's own log holds it
    #[arg(long, group = "shown")]
    pub word: Option<WordId>,
}

impl LetArgs {
    /// The rows, refused where one names a whole task.
    fn rows(&self) -> Result<&[String], Refusal> {
        match self.rows.iter().find(|name| !name.contains('/')) {
            Some(task) => Err(Refusal::new(format!(
                "{task} names no row: give each as {task}/<row>"
            ))),
            None => Ok(&self.rows),
        }
    }

    fn given(&self) -> Result<Given<'_>, Refusal> {
        match self.decision {
            Some(id) => Ok(Given::Decision(id)),
            None => Given::of(self.body_file.as_ref(), self.word),
        }
    }
}

/// `co staff lift`: ends the hold, or a person's stops of members, on the owner's words.
#[derive(Debug, Args)]
pub struct LiftArgs {
    /// the stopped members; none lifts the hold
    pub members: Vec<String>,
    /// where the owner said it
    #[command(flatten)]
    pub words: SpokenArgs,
}

/// The owner's words for a hold or a lift: a message typed to the manager, or a word from the page.
#[derive(Debug, Args)]
#[group(required = true, multiple = false)]
pub struct SpokenArgs {
    /// the whole of the owner's message; - reads standard input
    #[arg(long)]
    pub body_file: Option<BodyFile>,
    /// the owner's word from the page, W-…, as this Mac's own log holds it
    #[arg(long)]
    pub word: Option<WordId>,
}

impl SpokenArgs {
    fn given(&self) -> Result<Given<'_>, Refusal> {
        Given::of(self.body_file.as_ref(), self.word)
    }
}

/// Where the owner's words stand.
enum Given<'g> {
    /// A message typed to the manager.
    Message(&'g BodyFile),
    /// A word from the page.
    Word(WordId),
    /// A decision that quotes either.
    Decision(DecisionId),
}

impl<'g> Given<'g> {
    fn of(
        body: Option<&'g BodyFile>,
        word: Option<WordId>,
    ) -> Result<Given<'g>, Refusal> {
        match (word, body) {
            (Some(id), _) => Ok(Given::Word(id)),
            (None, Some(body)) => Ok(Given::Message(body)),
            (None, None) => Err(Refusal::new("give --body-file or --word")),
        }
    }
}

/// The owner's words, with what shows them.
enum Spoken {
    /// Words the manager gives, and the prompts typed into the manager's current conversation, oldest first.
    Prompt { words: String, typed: Vec<Prompted> },
    /// A decision's words, the moment they were said before, and the prompts typed into the manager's current
    /// conversation, oldest first.
    Quoted {
        words: String,
        before: Timestamp,
        typed: Vec<Prompted>,
    },
    /// A word from the page: its number, when it was said, what the owner typed, and the prompts typed into the manager's
    /// current conversation, oldest first.
    Word {
        id: WordId,
        at: At,
        typed: String,
        prompts: Vec<Prompted>,
    },
}

impl Spoken {
    fn proof(&self) -> Proof<'_> {
        match self {
            Spoken::Prompt { words, typed } => Proof::Prompt { words, typed },
            Spoken::Quoted {
                words,
                before,
                typed,
            } => Proof::Quoted {
                words,
                before: *before,
                typed,
            },
            Spoken::Word {
                id,
                at,
                typed,
                prompts,
            } => Proof::Word {
                id: *id,
                at: *at,
                typed,
                prompts,
            },
        }
    }

    /// The words, as they go on record.
    fn words(&self) -> &str {
        match self {
            Spoken::Prompt { words, .. } | Spoken::Quoted { words, .. } => words,
            Spoken::Word { typed, .. } => typed,
        }
    }
}

/// The owner's words for a hold or a lift, and what they change.
struct Words<'w> {
    /// The words.
    spoken: Spoken,
    /// The company's store, whose staff log takes the change.
    store: &'w Store,
    /// The members.
    directory: Directory,
    /// What stamps the change.
    clock: Arc<dyn Clock + Send + Sync>,
    /// The hearing over the store, the session records and the transcripts, which tells a member's stop.
    hearing: StoreHearing,
}

impl<'w> Words<'w> {
    /// What `named` lets go on: tasks the store has, and rows, each `T-0001/Row` as its task's plan has it; refused for any
    /// other, so misspelt work is never said to go on while it is held.
    /// `flag` stands before each name in a refusal.
    fn excepted(&self, flag: &str, named: &[String]) -> Result<Except, Refusal> {
        let reading = self.store.reading();
        named
            .iter()
            .map(|name| {
                let Some((task, row)) = name.split_once('/') else {
                    let task = reading.load(name);
                    return task
                        .map(|task| task.id)
                        .map_err(|error| Refusal::new(format!("{flag}{name}: {error}")));
                };
                let plan = reading
                    .plan(task)
                    .map_err(|error| Refusal::new(format!("{flag}{name}: {error}")))?;
                match plan.every().iter().any(|planned| planned.id() == row) {
                    true => Ok(name.clone()),
                    false => Err(Refusal::new(format!(
                        "{flag}{name}: the plan of {task} has no row {row}"
                    ))),
                }
            })
            .collect()
    }

    /// The words `given` names, read by `quote` where they are a word from the page; refused when they hold a credential,
    /// since the staff log is pushed, or when the caller holds no role of `seat`. They change the store `checked` opened.
    fn of(
        ctx: &'w Context<'_>,
        checked: &Checked<StaffArgs>,
        given: Given<'_>,
        seat: Seat,
        quote: impl FnOnce(&Said) -> Result<&str, NoQuote>,
    ) -> Result<Words<'w>, Refusal> {
        let company = &ctx.company;
        let store = company.store(checked)?;
        let (directory, me) = company.seated(store, seat.roles, seat.what)?;
        let hearing = company.hearing(store.reading())?;
        let word = |id: &WordId| {
            let said = daemon::ask::<ShowRoute>(company.daemon()?, id, ANSWER)?;
            Ok::<_, Refusal>(Spoken::Word {
                id: said.id,
                at: said.at,
                typed: quote(&said)?.to_owned(),
                // A word needs no conversation: without one, a stop typed there counts from its line, which is later.
                prompts: hearing.typed(&me).unwrap_or_default(),
            })
        };
        let spoken = match given {
            Given::Word(id) => word(&id)?,
            Given::Decision(id) => {
                let ledger = Ledger::of(&**store.reading())?;
                let today = company.clock().now().utc_day();
                let decision =
                    ledger.in_force(id, &Moment::at(&**store.reading(), today))?;
                match &decision.word {
                    Some(said) => word(&said.id)?,
                    None => Spoken::Quoted {
                        words: decision.words.clone(),
                        before: decision.said_before(),
                        typed: hearing.typed(&me)?,
                    },
                }
            }
            Given::Message(_) if seat.paged && !directory.is_manager(&me) => {
                return Err(Refusal::new(format!(
                    "{} belongs to the {} on a word from {OWNER}'s page alone: give --word",
                    seat.what.trim_end_matches(" belongs"),
                    called(TEAM_LEAD)
                )));
            }
            Given::Message(body) => Spoken::Prompt {
                words: body.read()?,
                typed: hearing.typed(&me)?,
            },
        };
        company.loggable(spoken.words(), "the words hold")?;
        Ok(Words {
            spoken,
            store,
            directory,
            clock: company.clock(),
            hearing,
        })
    }

    /// Writes the change `make` reads off the staff log's roster, the proof of the words and now, under the store's lock,
    /// as a line of `kind`; answers what `make` made.
    fn change<T: Clone>(
        &self,
        kind: &str,
        mut make: impl FnMut(&Roster, &Proof<'_>, Timestamp) -> Result<T, Refusal>,
    ) -> Result<T, Refusal>
    where
        Change: From<T>,
    {
        self.store.write(|write| {
            let change =
                make(&Roster::of(write)?, &self.spoken.proof(), self.clock.now())?;
            write.add_rows(&[Change::from(change.clone())], kind)?;
            Ok(change)
        })
    }

    /// Asks the daemon to tell the members of the hold or the lift the roster holds now, once each: a change just
    /// written, or one whose word did not go out before.
    fn tell(&self, ctx: &Context<'_>) -> Result<Option<Told>, Refusal> {
        let daemon = ctx.company.daemon()?;
        daemon::ask::<HeldRoute>(daemon, &(), ANSWER).map_err(|e| {
            Refusal::new(format!(
                "no member was told: {e}; the same command again tells them once the daemon answers"
            ))
        })
    }

    /// Each member `names` names, by its session, with when a person's stop of it began; refused for a name that
    /// is not one member, or one no stop of stands.
    fn stops(&self, names: &[String]) -> Result<BTreeMap<String, Timestamp>, Refusal> {
        let mut stops = BTreeMap::new();
        for name in names {
            let [member] = self.directory.resolve(name)?.try_into().map_err(
                |found: Vec<String>| {
                    Refusal::new(format!(
                        "{name} names {} members; name one",
                        found.len()
                    ))
                },
            )?;
            let session: CompanySession = member
                .parse()
                .map_err(|e| Refusal::new(format!("{name} has no session id: {e}")))?;
            let began = self
                .hearing
                .stop_began(&session, name)?
                .ok_or_else(|| Refusal::new(format!("no stop of {name} stands")))?;
            let began = Timestamp::try_from(began).map_err(|error| {
                Refusal::new(format!(
                    "the time {name}'s stop began does not read: {error}"
                ))
            })?;
            stops.insert(member, began);
        }
        Ok(stops)
    }

    /// Prints the line of the change, and the notice's line when one went out; refused with the change's refusal,
    /// else the notice's. A notice that went out prints even when the change was refused: it told a change written
    /// before, whose word had not gone out.
    fn print(
        ctx: &mut Context<'_>,
        change: Result<String, Refusal>,
        told: Result<Option<Told>, Refusal>,
    ) -> Result<ExitCode, Refusal> {
        let mut text = String::new();
        if let Ok(line) = &change {
            text.push_str(&format!("{line}\n"));
        }
        if let Ok(Some(told)) = &told {
            text.push_str(
                &Sent {
                    address: &told.address,
                    sent: &told.sent,
                }
                .to_string(),
            );
        }
        ctx.out.print(text)?;
        change?;
        told?;
        Ok(ExitCode::SUCCESS)
    }
}

impl UsageArgs {
    /// Prints each harness member's limits from its launcher's record, in roster order.
    fn run(self, ctx: &mut Context<'_>) -> Result<ExitCode, Refusal> {
        let company = &ctx.company;
        let home = company.home()?;
        let roster = Roster::of(&**company.reader()?)
            .map_err(|e| Refusal::new(format!("co harness usage: {e}")))?;
        let usages: Vec<HarnessUsage<'_>> = roster
            .members()
            .iter()
            .filter_map(|member| {
                let vendor: Vendor = member.harness.parse().ok()?;
                let record = LauncherRecord::look(&home.launchers().join(&member.name));
                Some(HarnessUsage {
                    member: &member.name,
                    vendor: vendor.plan(),
                    at: record.limits_at,
                    limits: record.limits,
                })
            })
            .collect();
        let printed = match self.json {
            true => serde_json::to_string(&usages)
                .map_err(|e| Refusal::new(format!("co harness usage: {e}")))?,
            false => usages
                .iter()
                .map(HarnessUsage::line)
                .collect::<Vec<_>>()
                .join("\n"),
        };
        ctx.out
            .write_all(format!("{printed}\n").as_bytes())
            .map_err(|e| Refusal::new(format!("co harness usage: {e}")))?;
        Ok(ExitCode::SUCCESS)
    }
}

impl RunArgs {
    /// Runs the member's launcher until a signal stops it, to `128 + signum`, or a new co build reloads it, to 0.
    fn run(self, ctx: &mut Context<'_>) -> Result<ExitCode, Refusal> {
        let refused = |e: &dyn fmt::Display| {
            Refusal::new(format!("co harness run {}: {e}", self.member))
        };
        let company = &ctx.company;
        let home = company.home()?;
        let build = company.build().pinned().map_err(|e| refused(&e))?;
        // An outside harness starts only while the company's settings read.
        company.config()?;
        let roster = Roster::of(&**company.reader()?).map_err(|e| refused(&e))?;
        let member = roster
            .member(&self.member)
            .ok_or_else(|| refused(&"no member of the staff has that name"))?;
        let vendor: Vendor = member.harness.parse().map_err(|e| refused(&e))?;
        let session: CompanySession = member.session.parse().map_err(|e| refused(&e))?;
        let name: MemberName = member.name.parse().map_err(|e| refused(&e))?;
        let config = HarnessToml::of(&build).map_err(|e| refused(&e))?;
        let row = config.member(&name).map_err(|e| refused(&e))?;
        let work = home.path().join(&row.work);
        let folder = home.launchers().join(name.as_str());
        let install = config
            .install(vendor, home.path(), folder.clone())
            .map_err(|e| refused(&e))?;
        let adapter = vendor.adapter(install).map_err(|e| refused(&e))?;
        let main = company.main_checkout()?;
        let pinned = company.role_card(&main, &member.role)?;
        let co = home.co().display().to_string();
        let text = row.card(Card::of(member, &build).map_err(|e| refused(&e))?.text(
            &pinned,
            &co,
            Hears::Wake,
        ));
        let skills = home.claude_skills();
        let mail = DaemonMail(company.daemon()?);
        let doorbell = Doorbell::of(home);
        let unwound = Unwound::hold().map_err(|e| refused(&e))?;
        let launcher = Launch {
            card: co_adapters::Card {
                role: member.role.clone(),
                name: name.clone(),
                text,
            },
            member: name,
            session,
            folder,
            work,
            doorbell: &doorbell,
            skills: config
                .skills()
                .iter()
                .map(|skill| skills.join(skill))
                .collect(),
            co,
            build: Some(main.join("bin").join("co-current")),
            adapter,
            mail: &mail,
            timing: Timing::LAUNCHD,
        }
        .open()
        .map_err(|e| refused(&e))?;
        let stopper = launcher.stopper();
        let waiting = unwound.notify(move |signal| stopper.stop(signal));
        let exit = launcher.run();
        drop(waiting);
        Ok(match exit {
            Exit::Reload => ExitCode::SUCCESS,
            Exit::Signal(_) => ExitCode::from(
                unwound
                    .exit_code()
                    .and_then(|code| u8::try_from(code).ok())
                    .unwrap_or(1),
            ),
        })
    }
}

/// The daemon, asked as the harness member whose launcher this process is.
struct DaemonMail<'d>(&'d dyn Daemon);

impl Mail for DaemonMail<'_> {
    fn unread(&self) -> Result<Unread, Unanswered> {
        match daemon::ask::<PromptRoute>(self.0, &(), ANSWER) {
            Ok(Delivery::Carries(messages)) => Ok(Unread::Ids(
                messages
                    .into_iter()
                    .map(|received| received.message.envelope.id)
                    .collect(),
            )),
            Ok(Delivery::Wait(wait)) => Ok(Unread::After(wait)),
            // As `co msg prompt`'s: a refused prompt is an empty one, and the next ring asks again.
            Ok(Delivery::Nothing) | Err(Unanswered::Refused(_)) => Ok(Unread::Nothing),
            Err(unanswered) => Err(unanswered),
        }
    }

    fn tell_managers(&self, text: &str) -> Result<(), Unanswered> {
        let notice = Outgoing::notice(MANAGER, text.to_owned());
        daemon::ask::<SendRoute>(self.0, &notice, ANSWER).map(drop)
    }
}

/// Claude Code's SessionStart hook input, the fields the card reads: the conversation that starts, resumes, clears or
/// compacts, named as `co hook post`'s input names it, and which of these it does.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartInput {
    /// The Claude conversation.
    #[serde(default)]
    pub session_id: Option<String>,
    /// What started it.
    #[serde(default)]
    pub source: Source,
}

/// What starts a conversation, as Claude Code's SessionStart hook says it.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    /// A new session.
    Startup,
    /// `/clear`: an empty conversation in the same session.
    Clear,
    /// A conversation that goes on.
    Resume,
    /// A copy of a conversation, with all that was said in it.
    Fork,
    /// A compaction of the conversation that runs.
    Compact,
    /// One this version does not know, or none.
    #[default]
    #[serde(other)]
    Other,
}

impl Source {
    /// Whether nothing is said yet in the conversation it starts; none where it starts no other one.
    fn empty(self) -> Option<bool> {
        match self {
            Source::Startup | Source::Clear => Some(true),
            Source::Resume | Source::Fork => Some(false),
            Source::Compact | Source::Other => None,
        }
    }
}

/// What a session's start changed for its member.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Start {
    /// Nothing `co` keeps: the same conversation goes on, or `co` tells this session of none.
    Same,
    /// The same conversation goes on, its earlier part put into a summary.
    Compacted,
    /// Another conversation began that remembers what the member did.
    Other,
    /// An empty one began.
    Empty,
    /// Another one began, and the staff log does not say so, for the reason given.
    Unwritten(String),
}

impl StartInput {
    /// The conversation that `session` began at `at` with this input; none where nothing changed for it, for one that is no
    /// member's, and where the staff log names no conversation of it yet: the session's plugin has the first one written.
    pub fn began(&self, roster: &Roster, session: &str, at: At) -> Option<Began> {
        let (conversation, empty) = (self.session_id.as_ref()?, self.source.empty()?);
        roster.by_session(session)?;
        let running = roster.running.get(session)?;
        (running.conversation != *conversation).then(|| Began {
            at,
            session: session.to_owned(),
            conversation: conversation.clone(),
            empty,
        })
    }

    /// Writes to the staff log which conversation the caller's session began. A claude started inside the member's own
    /// carries the member's session, and its start writes nothing.
    fn start(
        &self,
        company: &Company<'_>,
        checked: &Checked<StaffArgs>,
    ) -> Result<Start, Refusal> {
        if self.source == Source::Compact {
            return Ok(Start::Compacted);
        }
        let roster = Roster::of(&**company.reader()?)?;
        let session = &company.session()?.id;
        if !roster.running.contains_key(session) {
            return Ok(Start::Same);
        }
        let written = || -> Result<Option<Began>, Refusal> {
            let Some(began) = self.began(&roster, session, company.now().into()) else {
                return Ok(None);
            };
            if company.nested()? {
                return Ok(None);
            }
            let store = company.store(checked)?;
            store
                .write(|write| write.add_rows(&[Change::Began(began.clone())], BEGAN))?;
            Ok(Some(began))
        };
        Ok(match written() {
            Ok(None) => Start::Same,
            Ok(Some(began)) if began.empty => Start::Empty,
            Ok(Some(_)) => Start::Other,
            Err(why) => Start::Unwritten(why.to_string()),
        })
    }

    /// The input on standard input; none from a terminal or an empty input, and none, logged, from one that does not
    /// read or parse.
    fn read() -> Option<StartInput> {
        let mut stdin = io::stdin();
        if stdin.is_terminal() {
            return None;
        }
        let mut text = String::new();
        if let Err(error) = stdin.read_to_string(&mut text) {
            tracing::warn!(%error, "co staff card: standard input did not read");
            return None;
        }
        if text.trim().is_empty() {
            return None;
        }
        serde_json::from_str(&text)
            .inspect_err(|error| tracing::warn!(%error, "co staff card: standard input is no SessionStart input"))
            .ok()
    }
}

/// What a session's card holds: its text, and whether the session is a standing member's, whose shell the
/// card's hook sets up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardText {
    /// What the session reads.
    pub text: String,
    /// Whether the session is a standing member's: on the staff, and no manager.
    pub standing: bool,
    /// The role of the session's member, a manager's when it manages; none off the staff.
    pub role: Option<String>,
}

/// `co staff card`: what a session reads at start and after each compaction.
#[derive(Debug, Args)]
pub struct CardArgs {
    /// SessionStart: print only for a standing member
    #[arg(long)]
    pub hook: bool,
    /// the co command the member runs
    #[arg(long)]
    pub co: Option<String>,
}

/// What the card of a session reads: the store, the session, the build's tables, the home its Claude Code records
/// live in, and whether the session is itself a watcher's wake.
pub struct Desk<'d> {
    /// The company's store.
    pub store: &'d Arc<ReadStore>,
    /// The session the card is for.
    pub session: &'d Session,
    /// The build whose `roles.toml` and `reviews.toml` say what each role's card holds.
    pub build: &'d Build,
    /// The home whose Claude Code records name the live sessions and their transcripts.
    pub home: &'d Home,
    /// Whether this session is a watcher's wake, which ends with its turn and so never waits.
    pub in_wake: bool,
    /// Where the session's mod listens.
    pub doorbell: &'d Doorbell,
    /// What the daemon tells of the session.
    pub stands: &'d dyn Stands,
    /// What this start of the session changed.
    pub start: Start,
    /// Whether nothing is said yet in the member's own conversation, whatever the staff log says of it.
    pub began_empty: bool,
}

/// What the daemon tells of the session a card is for: a person's stop of it, and its open items.
pub trait Stands {
    /// The line the session reads first, as `msg.stands` words it; none while nothing keeps it. Refused when it
    /// cannot be told.
    fn line(&self) -> Result<Option<String>, Refusal>;

    /// The session's open items: the messages it has not read, the asks it owes an
    /// answer and its owed answers on what it learned.
    fn items(&self) -> Result<Vec<Item>, Refusal>;

    /// The questions asked in `tasks`.
    fn questions(&self, tasks: &[TaskId]) -> Result<TaskQuestions, Refusal>;

    /// The owner's decisions that hold for the member's open rows, as `room` takes them; none when none holds. Those without room
    /// follow as messages. One that `goes_on` holds them, and reads only which of its rows are stopped.
    fn decided(&self, room: HookRoom, goes_on: bool) -> Result<Option<String>, Refusal>;

    /// What goes on now.
    fn overview(&self) -> Result<Overview, Refusal>;

    /// How the open requests stand that the member goes on with.
    fn requests(&self) -> Result<Part, Refusal>;
}

impl Stands for Company<'_> {
    /// The daemon's `msg.stands` for the session that runs the card, judged over the transcript reads the daemon
    /// keeps.
    fn line(&self) -> Result<Option<String>, Refusal> {
        Ok(daemon::ask::<StandsRoute>(self.daemon()?, &(), ANSWER)?)
    }

    fn items(&self) -> Result<Vec<Item>, Refusal> {
        self.queue()
    }

    fn questions(&self, tasks: &[TaskId]) -> Result<TaskQuestions, Refusal> {
        self.of(tasks)
    }

    fn decided(&self, room: HookRoom, goes_on: bool) -> Result<Option<String>, Refusal> {
        let asked = match goes_on {
            true => DecisionsAsk::GoesOn(room),
            false => DecisionsAsk::InForce(room),
        };
        Ok(daemon::ask::<DecisionsRoute>(
            self.daemon()?,
            &asked,
            ANSWER,
        )?)
    }

    fn overview(&self) -> Result<Overview, Refusal> {
        Ok(daemon::ask::<OverviewRoute>(self.daemon()?, &(), ANSWER)?)
    }

    fn requests(&self) -> Result<Part, Refusal> {
        Ok(daemon::ask::<RequestsRoute>(self.daemon()?, &(), ANSWER)?)
    }
}

impl CardArgs {
    /// The text the session reads: what keeps it from its work first, then a standing member's card at main's head
    /// (`pinned`, by its role), or a manager's card, whole without `--hook` and within one hook's output with it; any
    /// other session is refused without `--hook`.
    pub fn text(
        &self,
        desk: &Desk<'_>,
        co: &str,
        pinned: impl FnOnce(&str) -> Result<Pinned, Refusal>,
    ) -> Result<CardText, Refusal> {
        let roster = Roster::of(&**desk.store)?;
        // The roster names a standing member's own session; any other is looked up in every task's log.
        let directory = match roster.by_session(&desk.session.id) {
            Some(_) => None,
            None => Some(Directory::load(desk.store)?),
        };
        let me = directory
            .as_ref()
            .map_or(Some(desk.session.id.as_str()), |directory| {
                directory.member(desk.session)
            });
        let member = me.and_then(|me| roster.by_session(me));
        let mut text = String::new();
        if me.is_some()
            && let Some(line) = desk.stands(&roster)
        {
            text.push_str(&format!("{line}\n"));
        }
        let manages = match &directory {
            Some(directory) => directory.manages(desk.session),
            None => member.is_some_and(|member| member.role == MANAGER),
        };
        match member {
            Some(member) => {
                let pinned = pinned(&member.role)?;
                if desk.waking(&member.session) {
                    text.push_str(BESIDE);
                }
                if let Start::Unwritten(why) = &desk.start {
                    text.push_str(&format!(
                        "`co` could not write that this conversation began: {why}. Until it does, no new row reaches \
                         you: tell your team lead now.\n\n"
                    ));
                }
                let card = Card::of(member, desk.build)?;
                let hears = match desk.in_wake {
                    true => Hears::Wake,
                    false => Hears::of(member, desk.doorbell),
                };
                text.push_str(&card.text(&pinned, co, hears));
                if desk.start == Start::Compacted {
                    text.push_str(&card.compacted());
                }
                let leads = member.role == TEAM_LEAD;
                if !leads && desk.start == Start::Empty {
                    text.push_str(&format!(
                        "\n\nThis conversation is empty. `{co} next` names what waits on you, and `{co} summary <task> <row>` \
                         prints how far a row of yours is.\n"
                    ));
                }
                let mut room = self.room();
                room.take(&format!("{text}{GAP}"));
                // A lead goes on from what the store holds.
                if leads && desk.began_empty && !desk.in_wake {
                    let page = match desk.stands.overview() {
                        Ok(overview) => overview.text(co, room.less(DECISIONS)),
                        Err(why) => format!(
                            "What goes on now was not read: {why}. `{co} staff overview` prints it.\n"
                        ),
                    };
                    let page = format!("{GAP}{page}");
                    room.take(&page);
                    text.push_str(&page);
                } else {
                    let own = match desk.stands.requests() {
                        Ok(own) if own.is_empty() => String::new(),
                        Ok(own) => {
                            format!("{GAP}{}", own.within(room.less(DECISIONS), co))
                        }
                        Err(why) => format!(
                            "{GAP}How your open requests stand was not read: {why}. `{co} pr state <link>` prints one.\n"
                        ),
                    };
                    room.take(&own);
                    text.push_str(&own);
                }
                // A terminal prints all, whatever its member's chat holds, and one that begins holds none.
                let goes_on = self.hook && desk.start == Start::Same && !desk.began_empty;
                match desk.stands.decided(room, goes_on) {
                    Ok(None) => {}
                    Ok(Some(decided)) => text.push_str(&format!("{GAP}{decided}\n")),
                    Err(why) => text.push_str(&format!(
                        "{GAP}{OWNER}'s decisions for your rows were not read: {why}. `co decision list <task> --row \
                         <row>` prints them.\n"
                    )),
                }
            }
            None => {
                if !self.hook && !manages {
                    return Err(Refusal::new(format!(
                        "this session is not on the staff: its {} puts it there with `co staff hire`",
                        called(MANAGER)
                    )));
                }
                if me.is_some_and(|me| desk.waking(me)) {
                    text.push_str(BESIDE);
                }
                if manages {
                    let mut room = self.room();
                    room.take(&text);
                    text.push_str(
                        &ManagerCard::of(desk.store, desk.stands, co)?.text(room),
                    );
                }
            }
        }
        Ok(CardText {
            text,
            standing: member.is_some_and(|member| member.role != MANAGER),
            role: match manages {
                true => Some(MANAGER.to_owned()),
                false => member.map(|member| member.role.clone()),
            },
        })
    }
}

impl CardArgs {
    /// The room of the text: a hook's, or a terminal's.
    fn room(&self) -> HookRoom {
        match self.hook {
            true => HookRoom::hook(),
            false => HookRoom::endless(),
        }
    }
}

/// The characters of a start that its page or the member's requests leave for the owner's decisions.
const DECISIONS: usize = 1_000;

impl Desk<'_> {
    /// What keeps the session from its work, as the line it reads first: the owner's hold, else a person's stop of it;
    /// while that cannot be told, a line saying so.
    fn stands(&self, roster: &Roster) -> Option<String> {
        if let Some(hold) = &roster.hold {
            return Some(hold.at_start());
        }
        self.stands.line().unwrap_or_else(|why| {
            Some(format!(
                "the daemon did not say whether a stop of yours stands: {why}; wait for {OWNER}"
            ))
        })
    }

    /// Whether a watcher's wake of `member` runs now; never inside a wake, whose own claude is no wake.
    fn waking(&self, member: &str) -> bool {
        if self.in_wake {
            return false;
        }
        match SessionRecords(self.home.claude_sessions()).all() {
            Ok(records) => Wakes::default().runs(member, &records),
            Err(error) => {
                tracing::warn!(%member, %error, "co staff card: whether a wake runs beside is not told");
                false
            }
        }
    }
}
