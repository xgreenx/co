//! A member's step, told to the daemon, which may look for the memories that fit it while the work goes on; and what an earlier
//! look found, handed over beside a later step. Where the looks are off for everybody a step costs the read of one small file.

use std::time::Duration;

use co_core::{
    CompanySession,
    Home,
    HookRoom,
    Refusal,
    daemon::{
        StoreId,
        ask,
    },
};
use co_memory::finder::{
    About,
    Hands,
    StepAsk,
    StepRoute,
    Switch,
    Waiting,
};
use co_session::session::Thread;
use serde::Deserialize;
use serde_json::value::RawValue;

use crate::{
    Company,
    cmd::{
        hook::{
            post::{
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
}

impl Steps<'_> {
    /// The switch of the daemon that serves the caller's store.
    fn switch(&self) -> Result<Switch, Refusal> {
        let tasks = Desk::tasks(self.company.env(), self.company.build())?;
        Ok(Switch::of(self.home, &StoreId::of(&tasks)?))
    }

    /// Tells the daemon of the step in the hook's input `text`, read as `input`: a call that returned, or a prompt.
    pub(crate) fn tell_input(&self, input: &PostInput, text: &str) {
        let Some((_, thread)) = input.reader() else {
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
                    })
            }
            (None, Some(words)) => Some(About::Prompt(words.to_owned())),
            (None, None) => None,
        };
        if let Some(about) = about {
            self.tell(thread, about);
        }
    }

    /// Tells the daemon that `thread` came to the step `about`. Where that fails nothing is looked for, and the step goes on.
    pub(crate) fn tell(&self, thread: Thread, about: About) {
        let told = || -> Result<(), Refusal> {
            if !self.switch()?.now().map_err(Refusal::of)?.is_any() {
                return Ok(());
            }
            let desk = Desk::of(self.company.env(), self.company.build())?;
            let daemon = desk.daemon()?.restarting_within(Duration::ZERO);
            let about = about.cut();
            ask::<StepRoute>(&daemon, &StepAsk { thread, about }, DEADLINE)
                .map_err(Refusal::of)
        };
        if let Err(error) = told() {
            tracing::warn!(%error, "co hook: the daemon was not told of a step");
        }
    }

    /// Adds what was found for the reader of `input`, in the room left after `added`.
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
            seen: (thread == Thread::Main).then(|| Seen::of(self.home, &conversation)),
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
    /// What the conversation has read; none for a subagent, whose reading is not the conversation's.
    seen: Option<Seen>,
    added: &'a mut Vec<String>,
}

impl Beside<'_> {
    /// What the conversation notes of the memory `id`.
    fn named(id: &str) -> String {
        format!("memory {id}")
    }
}

impl Hands for Beside<'_> {
    fn is_on(&self, member: &CompanySession) -> bool {
        self.steps
            .switch()
            .is_ok_and(|switch| switch.is_on(member.as_str()))
    }

    fn has(&self, id: &str) -> bool {
        let has = self
            .seen
            .as_ref()
            .map(|seen| seen.has(&[Beside::named(id)]));
        has.is_some_and(|has| has.is_ok_and(|has| !has.is_empty()))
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

    fn read(&mut self, ids: &[String]) {
        let names: Vec<String> = ids.iter().map(|id| Beside::named(id)).collect();
        let told = self
            .seen
            .as_ref()
            .map(|seen| seen.told(names.iter().map(String::as_str)));
        if let Some(Err(error)) = told {
            tracing::warn!(%error, "co hook: a memory is not noted as read, so it may be told again");
        }
    }
}
