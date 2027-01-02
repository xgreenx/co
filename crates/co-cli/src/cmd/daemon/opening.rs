//! What the daemon opens in a chat that comes to the conversation of an action: it takes a review as its member would, and
//! reads the rules that the member works by.

use std::{
    collections::BTreeSet,
    ffi::OsString,
    process,
    sync::{
        Arc,
        Mutex,
    },
};

use co_core::{
    Build,
    CompanySession,
    Env,
    Home,
    Refusal,
    SystemClock,
    Whole as _,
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
use co_watch::{
    calls::{
        SeatTakes,
        Taken,
    },
    conversations::exchange::{
        Came,
        Crowded,
        LaidCalls,
        Marks,
        Opened,
        Opens,
    },
};

use super::relaying::LaysAgain;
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
pub struct OwnSeat {
    sits: Arc<Mutex<Option<Sits>>>,
    /// Held while somebody sits there: the next one waits.
    turn: Arc<Mutex<()>>,
}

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
        *self.0.sits.lock().whole() = None;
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
        let turn = self.turn.lock().whole();
        *self.sits.lock().whole() = Some(Sits {
            asking,
            conversation,
        });
        let seated = Seated(self);
        let ran = run();
        drop(seated);
        drop(turn);
        ran
    }

    /// Who has it, where `caller` is this very process.
    fn of(&self, caller: &Caller) -> Option<Sits> {
        let own = process::id().cast_signed();
        let is_own =
            caller.pid == own && Process(own).version() == Some(caller.pid_version);
        self.sits.lock().whole().clone().filter(|_| is_own)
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
        Ok(self.takes_again(came, taken, (owed, None))?.0)
    }

    /// The same, and whether it tells only what is new to who has the look before. For a chat that is compacted now, `stays` has
    /// the marks of the parts of reviews that it keeps.
    pub fn takes_again(
        &self,
        came: Came<'_>,
        taken: Taken,
        (owed, stays): (&[Owed], Option<&BTreeSet<String>>),
    ) -> Result<(Opened, bool), Refusal> {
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
            rests,
        } = SeatArgs::opened(
            (&place, &self.store),
            (taken, &owed),
            (&self.copies, stays),
        )?;
        let parts = calls.iter().flat_map(|call| SeenPart::marks(&call.printed));
        let look = keeps.map(|keeps| serde_json::to_string(&keeps));
        let marks = Marks {
            parts: parts.chain(words.iter().map(|one| mark(one))).collect(),
            look: look.transpose().map_err(Refusal::of)?,
            head,
            ..Marks::default()
        };
        let opened = Opened {
            calls,
            marks,
            ..Opened::default()
        };
        Ok((opened, rests))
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
        Reader::keeps(&laid.marks)
    }

    /// Writes down the look that `marks` have.
    fn keeps(marks: &Marks) -> Result<(), Refusal> {
        let Some(look) = &marks.look else {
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

impl TakesReviews {
    /// The member of `session`, as it asks; none where nobody on the staff has it.
    fn asking(&self, session: &str) -> Result<Option<Asking>, Refusal> {
        let roster = self.reader.store.reading().roster()?;
        let Some(member) = roster.by_session(session) else {
            return Ok(None);
        };
        let session: CompanySession = session.parse().map_err(Refusal::of)?;
        Ok(Some(Asking {
            name: member.name.parse().map_err(Refusal::of)?,
            member: session.clone(),
            session,
        }))
    }

    /// What the review `taken` prints to the member of `asking`, whose chat `came` to it, with the asks that wait there; and
    /// whether that tells only what is new to who has the look before. For a chat that is compacted now, `stays` has the marks of
    /// what it keeps.
    fn prints(
        &self,
        came: Came<'_>,
        (asking, taken): (Asking, Taken),
        stays: Option<&BTreeSet<String>>,
    ) -> Result<(Opened, bool), Refusal> {
        let at = taken.action.clone().map(NamedAction::Key);
        let owed = at.map(|at| self.runs.answer(&asking, at)).transpose()?;
        let owed = owed.unwrap_or_default();
        self.seat.during(asking, came.conversation.to_owned(), || {
            self.reader.takes_again(came, taken, (&owed, stays))
        })
    }
}

impl LaysAgain for TakesReviews {
    fn reads(&self, session: &str, conversation: &str) -> Result<Option<Taken>, Refusal> {
        match self.asking(session)? {
            Some(asking) => self.seats.held(&asking, &conversation.to_owned()),
            None => Ok(None),
        }
    }

    fn lays_again(
        &self,
        came: Came<'_>,
        taken: Taken,
        stays: &BTreeSet<String>,
    ) -> Result<(Vec<ShownCall>, bool), Refusal> {
        let Some(asking) = self.asking(came.session)? else {
            return Ok(Default::default());
        };
        let (Opened { calls, marks, .. }, rests) =
            self.prints(came, (asking, taken), Some(stays))?;
        Reader::keeps(&marks)?;
        Ok((calls, rests))
    }
}

impl Opens for TakesReviews {
    fn opens(&self, came: Came<'_>) -> Result<Opened, Refusal> {
        let Some(asking) = self.asking(came.session)? else {
            return Ok(Opened::default());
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
        let (mut opened, _) = self.prints(came, (asking, taken), None)?;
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

/// Opens an action as `opens` does, and says of a review that it does not fit into the conversation it is laid into.
pub struct WithSize<O> {
    /// What opens the action, with all that is laid for it.
    pub opens: O,
    /// The staff log.
    pub store: Arc<Store>,
    /// The settings.
    pub build: Build,
    /// The home folder, with the transcripts.
    pub home: Home,
}

impl<O> WithSize<O> {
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
        let held = held.unwrap_or(Crowded::BEGINS);
        let length = self.build.review_length().map_err(Refusal::of)?;
        let laid =
            length.tokens_in(opened.calls.iter().map(|call| call.printed.len()).sum());
        let crowded = Crowded {
            laid,
            held,
            most: size.by_claude(),
        };
        Ok(size.is_near(held.saturating_add(laid)).then_some(crowded))
    }
}

impl<O: Opens> Opens for WithSize<O> {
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
