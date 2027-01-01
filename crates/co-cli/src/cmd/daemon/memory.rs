//! `memory.step` and `memory.switch`: what the members' sessions tell of their steps, and for whom the daemon looks beside them.

use std::sync::Arc;

use co_core::{
    Clock,
    Home,
    Refusal,
    TaskId,
    daemon::{
        Caller,
        Handler,
        Reply,
        Route as _,
    },
};
use co_memory::{
    described::Text,
    finder::{
        Looks,
        Step,
        StepAsk,
        StepRoute,
        Switch,
        SwitchAsk,
        SwitchRoute,
        Switched,
        Switches,
        Turned,
        Who,
    },
};
use co_messages::{
    answer::{
        Asking,
        Identify,
    },
    members::Staff,
};
use co_session::session::SessionId;
use co_store::{
    roster::{
        Directory,
        Session,
    },
    store::ReadStore,
};
use serde_json::value::RawValue;

use super::described::{
    NearAsk,
    NearRoute,
    Nearby,
    Nearest,
};
use crate::cmd::ledger::Staffed;

/// Takes the members' steps and the switch, and finds the texts nearest to some words.
pub struct MemorySteps<C> {
    /// The looks; none while the daemon has no finder.
    pub looks: Option<Looks>,
    /// For whom they are on.
    pub switch: Arc<Switch>,
    /// The store, whose roster tells a member's conversation.
    pub store: Arc<ReadStore>,
    /// The members.
    pub staff: Arc<dyn Staff>,
    /// What names the member behind a request.
    pub identify: Arc<dyn Identify>,
    /// The home that holds the transcripts.
    pub home: Home,
    /// The time.
    pub clock: C,
    /// The texts of the memory.
    pub nearby: Arc<Nearby>,
}

impl<C: Clock> MemorySteps<C> {
    /// Has the step `asked` looked for, where the looks are on for its member. Whose it is, in which conversation and with which
    /// transcript, the daemon finds by the caller's processes and never by what it says: nobody has another's conversation read. The
    /// step of a session that runs inside another one is the outer one's by its processes, so none is looked for that names another
    /// conversation.
    fn step(&self, caller: &Caller, asked: StepAsk) -> Result<(), Refusal> {
        let Some(looks) = &self.looks else {
            return Ok(());
        };
        let asking = self.identify.asking(caller)?;
        if !self.switch.is_on(asking.member.as_str()) {
            return Ok(());
        }
        let roster = self.store.roster().map_err(Refusal::of)?;
        let conversation = self.identify.conversation(caller, &roster);
        let conversation: SessionId = conversation
            .ok_or_else(|| Refusal::new("no conversation is known of the caller"))?
            .parse()
            .map_err(Refusal::of)?;
        if conversation != asked.conversation {
            return Ok(());
        }
        let Asking {
            name,
            member,
            session,
        } = asking;
        let who = Who {
            member,
            name,
            session,
        };
        let projects = self.home.claude_projects();
        looks.add(Step::of(asked, who, &projects, self.clock.now()));
        Ok(())
    }

    /// Turns the looks on for a manager or a team lead, and off for any member, as `self_merge` does: on costs money.
    fn turn(&self, caller: &Caller, asked: SwitchAsk) -> Result<Switched, Refusal> {
        let asking = self.identify.asking(caller)?;
        let directory = self.staff.reach()?.directory;
        if asked.on && !directory.leads_work(asking.member.as_str()) {
            return Err(Refusal::new(
                "a manager or a team lead turns the memory's looks on; every member may turn them off",
            ));
        }
        let member = match &asked.member {
            None => None,
            Some(name) => Some(self.one(&directory, name)?),
        };
        let turned = Turned {
            by: asking.name,
            at: self.clock.now(),
        };
        let Switches { all, members, .. } = self
            .switch
            .turn(member.as_deref(), asked.on, turned)
            .map_err(|error| Refusal::new(format!("the switch did not turn: {error}")))?;
        let apart = members
            .into_iter()
            .map(|(member, on)| (directory.label(&member).to_owned(), on));
        Ok(Switched {
            all,
            apart: apart.collect(),
            has_finder: self.looks.is_some(),
        })
    }

    /// The texts nearest to the words of `asked` that the caller may read, and the member too that it names.
    fn near(&self, caller: &Caller, asked: &NearAsk) -> Result<Nearest, Refusal> {
        let asking = self.identify.asking(caller)?;
        let mut readers = vec![asking.member.to_string()];
        if let Some(name) = &asked.member {
            readers.push(self.one(&self.staff.reach()?.directory, name)?);
        }
        let readers = readers.into_iter().map(|id| Session { id, claude: None });
        let readers: Vec<Session> = readers.collect();
        let staffed = Staffed::of(&self.store, &self.nearby.memories.build)?;
        let may_read = |text: &Text| {
            let shows = |task: &TaskId| {
                let mut readers = readers.iter();
                readers.all(|reader| staffed.shows(task.as_str(), reader))
            };
            text.kept_by.as_ref().is_none_or(shows)
        };
        let now = self.clock.now();
        self.nearby.to(&asked.words, asked.most, now, may_read)
    }

    /// The one member that `name` names; refused for a role that several hold.
    fn one(&self, directory: &Directory, name: &str) -> Result<String, Refusal> {
        let mut named = directory.resolve(name)?;
        match (named.pop(), named.is_empty()) {
            (Some(member), true) => Ok(member),
            _ => Err(Refusal::new(format!(
                "{name} names several members: name one"
            ))),
        }
    }
}

impl<C: Clock + Send + Sync> Handler for MemorySteps<C> {
    fn routes(&self) -> &'static [&'static str] {
        &[StepRoute::NAME, SwitchRoute::NAME, NearRoute::NAME]
    }

    fn handle(
        &self,
        caller: &Caller,
        route: &str,
        ask: &RawValue,
    ) -> Reply<Box<RawValue>> {
        match route {
            SwitchRoute::NAME => SwitchRoute::reply(ask, |ask| self.turn(caller, ask)),
            NearRoute::NAME => NearRoute::reply(ask, |ask| self.near(caller, &ask)),
            _ => StepRoute::reply(ask, |ask| self.step(caller, ask)),
        }
    }
}
