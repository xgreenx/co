//! A member's step, told to the daemon, which may look for the memories that fit it while the work goes on; and what an earlier
//! look found, handed over beside a later step. Where the looks are off for everybody a step costs the read of one small file.

use std::{
    cell::OnceCell,
    time::Duration,
};

use co_core::{
    CompanySession,
    Home,
    HookRoom,
    PullRequestRef,
    Refusal,
    daemon::{
        Route,
        StoreId,
        ask,
    },
};
use co_memory::finder::{
    About,
    HandInAsk,
    HandInRoute,
    Hands,
    LooksAt,
    Remembered,
    StepAsk,
    StepRoute,
    Switch,
    Waiting,
};
use co_session::session::{
    SessionId,
    Thread,
};
use serde::Deserialize;
use serde_json::value::RawValue;

use crate::{
    Company,
    cmd::{
        hook::{
            post::{
                Conversation,
                Event,
                GAP,
                PostInput,
            },
            seen::Seen,
        },
        msg::Desk,
    },
};

/// How long the daemon has to take a step, which it does before it looks: each step of a member waits on it.
const DEADLINE: Duration = Duration::from_millis(500);
/// How long a review waits for what bears on it: past the longest look.
const FOR_REVIEW: Duration = LooksAt::WITHIN.saturating_add(Duration::from_secs(5));

/// The tool call in a hook's input, as Claude Code wrote it.
#[derive(Deserialize)]
struct Given {
    tool_name: String,
    tool_input: Box<RawValue>,
}

/// The steps of one member's session.
pub(crate) struct Steps<'a> {
    /// Whose company it is.
    pub(crate) company: &'a Company<'a>,
    /// The home that holds what waits.
    pub(crate) home: &'a Home,
    /// The caller's desk, once it is asked for; none where its session is not known.
    desk: OnceCell<Option<Desk>>,
}

impl<'a> Steps<'a> {
    /// Those of the caller, with what waits under `home`.
    pub(crate) fn of(company: &'a Company<'a>, home: &'a Home) -> Steps<'a> {
        Steps {
            company,
            home,
            desk: OnceCell::new(),
        }
    }

    fn desk(&self) -> Option<&Desk> {
        let desk = self.desk.get_or_init(|| {
            Desk::of(self.company.env(), self.company.build())
                .inspect_err(|error| tracing::debug!(%error, "co hook: whose step it is is not known"))
                .ok()
        });
        desk.as_ref()
    }

    /// The switch of the daemon that serves the caller's store.
    fn switch(&self) -> Result<Switch, Refusal> {
        let tasks = Desk::tasks(self.company.env(), self.company.build())?;
        Ok(Switch::of(self.home, &StoreId::of(&tasks)?))
    }

    /// Tells the daemon of the step in the hook's input `text`, read as `input`: a call that returned, or a prompt.
    pub(crate) fn tell_input(&self, input: &PostInput, text: &str) {
        let Some((conversation, thread)) = input.reader() else {
            return;
        };
        let about = match (input.call(), input.prompt()) {
            (Some(id), _) => {
                serde_json::from_str::<Given>(text)
                    .ok()
                    .map(|given| About::Call {
                        id: id.clone(),
                        tool: given.tool_name,
                        input: given.tool_input.get().to_owned(),
                        failed: input.event() == Event::PostToolUseFailure,
                    })
            }
            (None, Some(words)) => Some(About::Prompt(words.to_owned())),
            (None, None) => None,
        };
        if let Some(about) = about {
            self.tell(conversation.as_str(), thread, about);
        }
    }

    /// Tells the daemon that `thread` of `conversation` came to the step `about`. Where that fails nothing is looked for, and the
    /// step goes on. A session for which the looks are off asks nobody.
    pub(crate) fn tell(&self, conversation: &str, thread: Thread, about: About) {
        let asked = |conversation| StepAsk::of(conversation, thread, about);
        if let Err(error) = self.asks::<StepRoute>(conversation, asked, DEADLINE) {
            tracing::warn!(%error, "co hook: the daemon was not told of a step");
        }
    }

    /// What the daemon answers to what `asked` makes of `conversation`; none for a session for which the looks are off, which asks
    /// nobody.
    fn asks<R: Route>(
        &self,
        conversation: &str,
        asked: impl FnOnce(SessionId) -> R::Ask,
        within: Duration,
    ) -> Result<Option<R::Answer>, Refusal> {
        let switches = self.switch()?.now().map_err(Refusal::of)?;
        if !switches.is_any() {
            return Ok(None);
        }
        let Some(desk) = self.desk() else {
            return Ok(None);
        };
        if !switches.is_on(desk.session.as_str()) {
            return Ok(None);
        }
        let asked = asked(conversation.parse().map_err(Refusal::of)?);
        let daemon = desk.daemon()?.restarting_within(Duration::ZERO);
        ask::<R>(&daemon, &asked, within)
            .map(Some)
            .map_err(Refusal::of)
    }

    /// What the company's memory holds on the caller's review of `pr`, which says `words`, once it is looked for. None where that
    /// fails: no review waits for a memory.
    pub(crate) fn on_review(
        &self,
        pr: &PullRequestRef,
        words: impl FnOnce() -> String,
    ) -> Option<Remembered> {
        let conversation = Conversation::of_env(self.company.env())?;
        let asked = |conversation| HandInAsk::of(conversation, pr.clone(), words());
        let told = self.asks::<HandInRoute>(conversation.as_str(), asked, FOR_REVIEW);
        told.unwrap_or_else(|error| {
            tracing::warn!(%error, %pr, "co verdict: what the memory holds on a review is not known");
            None
        })
        .flatten()
    }

    /// Notes that the caller's conversation has the memories of `told` from now on.
    pub(crate) fn has_read(&self, told: &Remembered) {
        let Some(conversation) = Conversation::of_env(self.company.env()) else {
            return;
        };
        let seen = Seen::of(self.home, &conversation);
        let names: Vec<String> = told.ids.iter().map(|id| seen.memory(id)).collect();
        if let Err(error) = seen.told(names.iter().map(String::as_str)) {
            tracing::warn!(%error, "co verdict: a memory is not noted as read, so it may be told again");
        }
    }

    /// Adds what was found for the reader of `input`, in the room left after `added`. It goes before [`Steps::tell_input`]: what is
    /// found for a step comes with a later one.
    pub(crate) fn add_found(&self, input: &PostInput, added: &mut Vec<String>) {
        let Some((conversation, thread)) = input.reader() else {
            return;
        };
        // No look is for a conversation of another shape.
        let Ok(id) = conversation.as_str().parse() else {
            return;
        };
        let mut hands = Beside {
            steps: self,
            seen: Seen::of_thread(self.home, &conversation, &thread),
            added,
        };
        let waiting = Waiting::of(self.home, &id);
        if let Err(error) = waiting.hand(&thread, self.company.now(), &mut hands) {
            tracing::warn!(%error, "co hook: what was found for the conversation is not read");
        }
    }
}

/// Hands what was found over beside what a hook adds.
struct Beside<'a> {
    steps: &'a Steps<'a>,
    /// What the reader has read.
    seen: Seen,
    added: &'a mut Vec<String>,
}

impl Hands for Beside<'_> {
    fn session(&self) -> Option<CompanySession> {
        self.steps.desk().map(|desk| desk.session.clone())
    }

    fn is_on(&self, member: &CompanySession) -> bool {
        self.steps
            .switch()
            .is_ok_and(|switch| switch.is_on(member.as_str()))
    }

    fn has(&self, id: &str) -> bool {
        !self.seen.memories(&[id]).is_empty()
    }

    fn add(&mut self, text: String) -> bool {
        let mut room = HookRoom::hook();
        room.take(&self.added.join(GAP));
        let fits = room.take(&format!("{GAP}{text}"));
        if fits {
            self.added.push(text);
        }
        fits
    }

    fn read(&mut self, ids: &[String], place: u64) {
        let names: Vec<String> = ids.iter().map(|id| self.seen.memory(id)).collect();
        let told = self.seen.told_at(names.iter().map(String::as_str), place);
        if let Err(error) = told {
            tracing::warn!(%error, "co hook: a memory is not noted as read, so it may be told again");
        }
    }
}
