//! What the daemon opens in a chat that comes to the conversation of an action: it takes a review as its member would, and
//! reads the rules that the member works by.

use std::{
    cmp::Reverse,
    env,
    ffi::OsString,
    path::Path,
    process,
    sync::{
        Arc,
        Mutex,
    },
    time::Duration,
};

use co_command::count::{
    CountCall,
    TextRequest,
    Uncounted,
};
use co_core::{
    Build,
    CompanySession,
    Env,
    Home,
    Refusal,
    System,
    SystemClock,
    Whole as _,
    company::WAKE_MODEL,
    daemon::Caller,
};
use co_github::Mirrors;
use co_messages::{
    answer::{
        Answer as _,
        Identify,
    },
    envelope::Asking,
    messages::left_open::Owed,
    msg::runs::Runs,
};
use co_review::{
    kept::mark,
    reading::Printed,
};
use co_session::{
    shown::ShownCall,
    transcript::Transcript,
};
use co_store::{
    action::{
        Act,
        NamedAction,
    },
    order::Subtask,
    roster::{
        Roster,
        Session,
    },
    store::Store,
    task::Tasks as _,
};
use co_sys::Process;
use co_usage::headless::SignedIn as _;
use co_watch::{
    calls::{
        SeatTakes,
        Taken,
    },
    conversations::exchange::{
        Came,
        Crowded,
        LaidCalls,
        Laying,
        Marks,
        Opened,
        Opens,
    },
};

use crate::{
    Company,
    cmd::{
        company::{
            OpenedRow,
            StateArgs,
            TakeArgs,
            seat::{
                Keeps,
                Prints,
                SeatArgs,
            },
        },
        hook::{
            call::ToolCall,
            lines::Lines,
            post::Conversation,
            seen::{
                Seen,
                SeenPart,
            },
            triggers::{
                Said,
                Table,
            },
        },
    },
};

/// The member in whose place the daemon runs a command, which asks its own socket. A request counts as that member's only
/// where the kernel names the daemon's own process behind it, and only while the command runs.
#[derive(Clone, Default)]
pub struct OwnSeat(Arc<Mutex<Option<Sits>>>);

/// Who sits there.
#[derive(Clone)]
struct Sits {
    asking: Asking,
    conversation: String,
}

/// The seat while it is taken: nobody has it once this is gone.
struct Seated<'s>(&'s OwnSeat);

impl Drop for Seated<'_> {
    fn drop(&mut self) {
        *self.0.0.lock().whole() = None;
    }
}

impl OwnSeat {
    /// What `run` gives while the member of `asking` with its `conversation` has the seat.
    pub fn during<T>(
        &self,
        asking: Asking,
        conversation: String,
        run: impl FnOnce() -> T,
    ) -> T {
        *self.0.lock().whole() = Some(Sits {
            asking,
            conversation,
        });
        let seated = Seated(self);
        let ran = run();
        drop(seated);
        ran
    }

    /// Who has it, where `caller` is this very process.
    fn of(&self, caller: &Caller) -> Option<Sits> {
        let own = process::id().cast_signed();
        let is_own =
            caller.pid == own && Process(own).version() == Some(caller.pid_version);
        self.0.lock().whole().clone().filter(|_| is_own)
    }
}

/// Names who asks: whoever has the daemon's own seat, else as `others` does.
pub struct WithOwnSeat {
    /// The seat.
    pub seat: OwnSeat,
    /// What names every other caller.
    pub others: Arc<dyn Identify>,
}

impl Identify for WithOwnSeat {
    fn asking(&self, caller: &Caller) -> Result<Asking, Refusal> {
        match self.seat.of(caller) {
            Some(sits) => Ok(sits.asking),
            None => self.others.asking(caller),
        }
    }

    fn conversation(&self, caller: &Caller, roster: &Roster) -> Option<String> {
        match self.seat.of(caller) {
            Some(sits) => Some(sits.conversation),
            None => self.others.conversation(caller, roster),
        }
    }
}

/// Runs what opens an action in the place of its member.
pub struct Reader {
    /// The store.
    pub store: Arc<Store>,
    /// The settings.
    pub build: Build,
    /// The environment of the daemon.
    pub env: Env,
    /// The copies in which readers open the code under review.
    pub copies: Mirrors,
}

impl Reader {
    /// What the take prints in the chat that `came` to the review `taken`, with the asks `owed` at it.
    pub fn takes(
        &self,
        came: Came<'_>,
        taken: Taken,
        owed: &[Owed],
    ) -> Result<Opened, Refusal> {
        let owed = match taken.action.clone().map(NamedAction::Key) {
            Some(at) => Company::owes(&at, owed),
            None => String::new(),
        };
        let env = self.env_of(came);
        let place = self.place(&env, came);
        let Prints {
            calls,
            keeps,
            words,
            head,
            kinds,
        } = SeatArgs::opened((&place, &self.store), (taken, &owed), &self.copies)?;
        let parts = calls.iter().flat_map(|call| SeenPart::marks(&call.printed));
        let look = keeps.map(|keeps| serde_json::to_string(&keeps));
        let marks = Marks {
            parts: parts.chain(words.iter().map(|one| mark(one))).collect(),
            look: look.transpose().map_err(Refusal::of)?,
            head,
            ..Marks::default()
        };
        Ok(Opened {
            calls,
            marks,
            kinds: kinds
                .into_iter()
                .map(|kind| (kind.title, kind.bytes))
                .collect(),
            ..Opened::default()
        })
    }

    /// What the chat that `came` to `row` reads of it: its take, and where each of its open requests stands, as far as the daemon
    /// knows it.
    pub fn goes_on(&self, came: Came<'_>, row: &Subtask) -> Result<Opened, Refusal> {
        let env = self.env_of(came);
        let place = self.place(&env, came);
        let Some(OpenedRow {
            call,
            requests,
            code,
        }) = TakeArgs::opened((&place, &self.store), row)?
        else {
            return Ok(Opened::default());
        };
        let mut calls = vec![call];
        let mut left = Vec::new();
        for request in &requests {
            let stands = StateArgs::opened(&place, request).unwrap_or_else(|why| {
                tracing::warn!(%request, %why, "where a request stands is not laid in a chat");
                None
            });
            match stands {
                Some(call) => calls.push(call),
                None => left.push(StateArgs::command(request)),
            }
        }
        Ok(Opened {
            calls,
            left,
            marks: Marks {
                code: code.map(|code| code.to_string()),
                ..Marks::default()
            },
            ..Opened::default()
        })
    }

    /// The environment of the command that is run for the chat that `came`.
    fn env_of(&self, came: Came<'_>) -> Env {
        let mut env = self.env.clone();
        // No tool shows these results, so none cuts them.
        let shown = Printed::MOST.to_string();
        let [chat, runs] = Session::VARIABLES;
        let said = [
            (chat, came.session),
            (runs, came.conversation),
            (Printed::VARIABLE, &shown),
        ];
        let said = said.map(|(name, value)| (OsString::from(name), value.into()));
        env.0.extend(said);
        env
    }

    /// The company as the member of the chat that `came` finds it, whose commands have `env`.
    fn place<'e>(&self, env: &'e Env, came: Came<'_>) -> Company<'e> {
        let seat = Session {
            id: came.session.to_owned(),
            claude: Some(came.conversation.to_owned()),
        };
        Company::new(env, self.build.clone(), SystemClock)
            .in_chat(seat, came.folder.into())
    }

    /// Writes down that the chat that `came` to an action holds what `laid` tells of.
    pub fn lands(&self, came: Came<'_>, laid: &LaidCalls) -> Result<(), Refusal> {
        if let Act::Work(row) = &came.action.act {
            let env = self.env_of(came);
            return TakeArgs::landed((&self.place(&env, came), &self.store), row);
        }
        let place = Company::new(&self.env, self.build.clone(), SystemClock);
        let conversation: Conversation =
            came.conversation.parse().map_err(Refusal::of)?;
        let seen = Seen::of(place.home()?, &conversation);
        for mark in &laid.marks.parts {
            let part = SeenPart {
                mark: mark.clone(),
                length: laid.length,
            };
            seen.add(&part).map_err(Refusal::of)?;
        }
        let Some(look) = &laid.marks.look else {
            return Ok(());
        };
        let keeps: Keeps = serde_json::from_str(look).map_err(Refusal::of)?;
        keeps.write().map_err(Refusal::of)
    }
}

/// Opens the rows and the reviews that chats come to: a review it takes.
pub struct TakesReviews {
    /// The seats.
    pub seats: SeatTakes,
    /// What tells of the asks that wait at a review.
    pub runs: Runs,
    /// What prints them.
    pub reader: Reader,
    /// Whose requests those of the daemon count as meanwhile.
    pub seat: OwnSeat,
}

impl Opens for TakesReviews {
    fn opens(&self, came: Came<'_>) -> Result<Opened, Refusal> {
        let roster = self.reader.store.reading().roster()?;
        let Some(member) = roster.by_session(came.session) else {
            return Ok(Opened::default());
        };
        let session: CompanySession = came.session.parse().map_err(Refusal::of)?;
        let asking = Asking {
            name: member.name.parse().map_err(Refusal::of)?,
            member: session.clone(),
            session,
        };
        let conversation = came.conversation.to_owned();
        let change = match &came.action.act {
            Act::Review { change, .. } => change,
            Act::Work(row) => {
                return self
                    .seat
                    .during(asking, conversation, || self.reader.goes_on(came, row));
            }
            _ => return Ok(Opened::default()),
        };
        let taken = self
            .seats
            .take(&asking, &conversation, Some(change.clone()))
            .map_err(Refusal::of)?;
        // Nothing is laid yet: until then the reader's own take is the first one.
        let arrival = self.seats.takes_back_arrival(came.session);
        if taken.moves {
            return Err(Refusal::new(format!(
                "the review of {change} goes on in another conversation"
            )));
        }
        let at = taken.action.clone().map(NamedAction::Key);
        let owed = at.map(|at| self.runs.answer(&asking, at)).transpose()?;
        let owed = owed.unwrap_or_default();
        let mut opened = self.seat.during(asking, conversation, || {
            self.reader.takes(came, taken, &owed)
        })?;
        opened.marks.arrived = arrival;
        Ok(opened)
    }

    fn lands(&self, came: Came<'_>, laid: &LaidCalls) -> Result<(), Refusal> {
        if let Some(at) = laid.marks.arrived {
            self.seats.arrives(came.session.to_owned(), at);
        }
        self.reader.lands(came, laid)
    }
}

/// Opens an action as `opens` does, behind the texts that the rules of `triggers.toml` say at it, which its member would read
/// first: for a review those that its calls fire, for a row those that it does. A rule with a text brings that alone, as its line is
/// the head of it in a hook; the line of one without stands behind the take.
pub struct WithRules<O> {
    /// What opens the action.
    pub opens: O,
    /// The store.
    pub store: Arc<Store>,
    /// The settings.
    pub build: Build,
    /// The home folder, with the texts and the marks of what each conversation was told.
    pub home: Home,
}

impl<O> WithRules<O> {
    /// Lays the texts of the rules for the chat that `came` before `calls`, which open its action, and the lines of those that
    /// its row fires behind the first one, its take. The rules that it reads so.
    fn lays(
        &self,
        came: Came<'_>,
        calls: &mut Vec<ShownCall>,
    ) -> Result<Vec<String>, Refusal> {
        let conversation: Conversation =
            came.conversation.parse().map_err(Refusal::of)?;
        let store = self.store.reading();
        let roster = store.roster()?;
        let role = roster.by_session(came.session);
        let role = role.map(|member| member.role.as_str());
        let table = Table::of(&self.build)?.for_role(role);
        let lines = Lines::of(&self.home);
        let mut rules = Vec::new();
        let reads = match &came.action.act {
            Act::Work(at) => {
                let plan = store.plan(at.task.as_str()).map_err(Refusal::of)?;
                let task = store.shared(at.task.as_str()).map_err(Refusal::of)?;
                let mut piece = task.piece_of(&at.row);
                piece.insert(&at.row);
                let rows = plan.every().iter().filter(|row| piece.contains(row.id()));
                let said: Vec<Said<'_>> = rows
                    .flat_map(|row| table.said_at_row(row, &task.repos))
                    .collect();
                if let Some(take) = calls.first_mut() {
                    for said in lines.untold(&conversation, said.iter().cloned()) {
                        take.printed.push_str(&format!("\n{}\n", said.line));
                        rules.push(said.rule.to_owned());
                    }
                }
                lines.files(&conversation, said)
            }
            _ => {
                let fire: Vec<ToolCall> = calls.iter().map(ToolCall::from).collect();
                lines.reads(&table, &conversation, &fire)
            }
        };
        let (named, texts): (Vec<String>, Vec<ShownCall>) =
            reads.into_iter().map(|read| (read.rule, read.call)).unzip();
        rules.extend(named);
        calls.splice(..0, texts);
        Ok(rules)
    }
}

impl<O: Opens> Opens for WithRules<O> {
    fn opens(&self, came: Came<'_>) -> Result<Opened, Refusal> {
        let mut opened = self.opens.opens(came)?;
        match self.lays(came, &mut opened.calls) {
            Ok(rules) => opened.marks.rules = rules,
            Err(why) => {
                tracing::warn!(session = came.session, action = %came.action, %why, "a chat reads its rules itself");
            }
        }
        Ok(opened)
    }

    fn lands(&self, came: Came<'_>, laid: &LaidCalls) -> Result<(), Refusal> {
        // The rules last: one whose mark is missing is read once more, while an action not written down is opened anew.
        self.opens.lands(came, laid)?;
        let conversation: Conversation =
            came.conversation.parse().map_err(Refusal::of)?;
        let lines = Lines::of(&self.home);
        for rule in &laid.marks.rules {
            if let Err(error) = lines.mark(&conversation, rule) {
                tracing::warn!(%error, "a rule's mark did not write: the chat reads its text again");
            }
        }
        Ok(())
    }
}

/// How many kinds of a review are named where it does not fit.
const KINDS: usize = 3;

/// What counts the tokens of a text.
pub trait CountsTokens: Send + 'static {
    /// The tokens of `text`, as a model reads it.
    fn tokens(&self, text: &str) -> Result<u64, Uncounted>;
}

/// Claude's API, asked as the user who signed in.
pub struct ClaudeCount {
    /// What runs curl.
    pub runner: System,
    /// The environment of the daemon.
    pub env: Env,
}

impl ClaudeCount {
    /// How long the count may take: the next chat waits for it.
    const WITHIN: Duration = Duration::from_secs(10);
    const CURL: &str = "/usr/bin/curl";
}

impl CountsTokens for ClaudeCount {
    fn tokens(&self, text: &str) -> Result<u64, Uncounted> {
        let env = self.env.clone().signed_in();
        let call = CountCall::as_claude(&env, Path::new(Self::CURL), Self::WITHIN)?;
        // The model that the members run on.
        let request = TextRequest::of(&WAKE_MODEL, text);
        call.count(&request, &env::temp_dir(), &self.runner)
    }
}

/// Opens an action as `opens` does, and says of a review that it does not fit into the conversation it is laid into.
pub struct WithSize<O, C> {
    /// What opens the action, with all that is laid for it.
    pub opens: O,
    /// What counts the tokens.
    pub counts: C,
    /// The staff log.
    pub store: Arc<Store>,
    /// The settings.
    pub build: Build,
    /// The home folder, with the transcripts.
    pub home: Home,
}

impl<O, C: CountsTokens> WithSize<O, C> {
    /// Whether the review of `opened` leaves the conversation that `came` to it so full that Claude Code shortens it soon.
    fn crowded(
        &self,
        came: Came<'_>,
        opened: &Opened,
    ) -> Result<Option<Crowded>, Refusal> {
        let roster = self.store.reading().roster()?;
        let role = roster.by_session(came.session);
        let role = role.map(|member| member.role.as_str());
        let Some(size) = self.build.compaction(role).map_err(Refusal::of)? else {
            return Ok(None);
        };
        let id = came.conversation.parse().map_err(Refusal::of)?;
        let transcript = Transcript::of_session(&self.home.claude_projects(), &id);
        let held = transcript.map_err(Refusal::of)?;
        let held = held.map(|transcript| transcript.context());
        let held = held.transpose().map_err(Refusal::of)?.flatten();
        let is_near =
            |laid: u64| size.is_near(held.unwrap_or_default().saturating_add(laid));
        let text: String = opened
            .calls
            .iter()
            .map(|call| call.printed.as_str())
            .collect();
        // A token takes a byte or more, so a text of fewer bytes than there is room fits without a count.
        if !is_near(u64::try_from(text.len()).map_err(Refusal::of)?) {
            return Ok(None);
        }
        let laid = match self.counts.tokens(&text) {
            Ok(tokens) if !is_near(tokens) => return Ok(None),
            Ok(tokens) => Laying::Tokens(tokens),
            Err(error) => {
                tracing::warn!(session = came.session, action = %came.action, %error, "the tokens of a review are not counted");
                Laying::Characters(text.chars().count())
            }
        };
        let mut kinds = opened.kinds.clone();
        kinds.sort_by_key(|(_, bytes)| Reverse(*bytes));
        let parts = kinds.into_iter().take(KINDS);
        let parts = parts.map(|(kind, bytes)| (kind, bytes * 100 / text.len().max(1)));
        Ok(Some(Crowded {
            laid,
            held,
            most: size.by_claude(),
            kinds: parts.filter(|(_, part)| *part > 0).collect(),
        }))
    }
}

impl<O: Opens, C: CountsTokens> Opens for WithSize<O, C> {
    fn opens(&self, came: Came<'_>) -> Result<Opened, Refusal> {
        let mut opened = self.opens.opens(came)?;
        if matches!(came.action.act, Act::Review { .. }) {
            opened.crowded = self.crowded(came, &opened).unwrap_or_else(|why| {
                tracing::warn!(session = came.session, action = %came.action, %why, "whether a review fits is not known");
                None
            });
        }
        Ok(opened)
    }

    fn lands(&self, came: Came<'_>, laid: &LaidCalls) -> Result<(), Refusal> {
        self.opens.lands(came, laid)
    }
}
