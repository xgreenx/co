//! `memory.step`, `memory.hand_in` and `memory.switch`: what the members' sessions tell of their steps and of a review that they
//! hand in, and for whom the daemon looks.

use std::sync::Arc;

use co_core::{
    Clock,
    Home,
    Refusal,
    daemon::{
        Caller,
        Handler,
        Reply,
        Route as _,
    },
};
use co_memory::finder::{
    HandInAsk,
    HandInRoute,
    Looks,
    Remembered,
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
    roster::Directory,
    store::ReadStore,
};
use co_watch::calls::CallBoard;
use serde_json::value::RawValue;

/// Takes the members' steps and the switch.
pub struct MemorySteps<C> {
    /// The looks.
    pub looks: Looks,
    /// For whom they are on.
    pub switch: Arc<Switch>,
    /// The store, whose roster tells a member's conversation.
    pub store: Arc<ReadStore>,
    /// The members.
    pub staff: Arc<dyn Staff>,
    /// What names the member behind a request.
    pub identify: Arc<dyn Identify>,
    /// The review seats.
    pub board: CallBoard,
    /// The home that holds the transcripts.
    pub home: Home,
    /// The time.
    pub clock: C,
}

impl<C: Clock> MemorySteps<C> {
    /// Has the step `asked` looked for, where the looks are on for its member. None of a member that has the seat of a review, nor
    /// while nobody knows who has one: a reader of a change looks at it first without a memory, which could steer where it looks.
    fn step(&self, caller: &Caller, asked: StepAsk) -> Result<(), Refusal> {
        let Some(who) = self.whose(caller, &asked)? else {
            return Ok(());
        };
        let reviews = self.board.reviews_now(who.member.as_str(), None);
        if reviews.unwrap_or(true) {
            return Ok(());
        }
        self.looks.add(self.step_of(asked, who));
        Ok(())
    }

    /// What bears on the review `asked`, for a member that the looks are on for and that has a seat of the change.
    fn review(
        &self,
        caller: &Caller,
        asked: HandInAsk,
    ) -> Result<Option<Remembered>, Refusal> {
        let HandInAsk { change, step } = asked;
        let Some(who) = self.whose(caller, &step)? else {
            return Ok(None);
        };
        let change = Some(change.into());
        let reviews = self.board.reviews_now(who.member.as_str(), change);
        if !reviews.unwrap_or(false) {
            return Ok(None);
        }
        Ok(self.looks.now(&self.step_of(step, who)))
    }

    fn step_of(&self, asked: StepAsk, who: Who) -> Step {
        let projects = self.home.claude_projects();
        Step::of(asked, who, &projects, self.clock.now())
    }

    /// Whose step `asked` is; none where the looks are off for its member. Whose it is, in which conversation and with which
    /// transcript, the daemon finds by the caller's processes and never by what it says: nobody has another's conversation read. The
    /// step of a session that runs inside another one is the outer one's by its processes, so none is looked for that names another
    /// conversation.
    fn whose(&self, caller: &Caller, asked: &StepAsk) -> Result<Option<Who>, Refusal> {
        let asking = self.identify.asking(caller)?;
        if !self.switch.is_on(asking.member.as_str()) {
            return Ok(None);
        }
        let roster = self.store.roster().map_err(Refusal::of)?;
        let conversation = self.identify.conversation(caller, &roster);
        let conversation: SessionId = conversation
            .ok_or_else(|| Refusal::new("no conversation is known of the caller"))?
            .parse()
            .map_err(Refusal::of)?;
        if conversation != asked.conversation {
            return Ok(None);
        }
        let Asking {
            name,
            member,
            session,
        } = asking;
        Ok(Some(Who {
            member,
            name,
            session,
        }))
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
            has_finder: self.looks.is_on(),
        })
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
        &[StepRoute::NAME, HandInRoute::NAME, SwitchRoute::NAME]
    }

    fn handle(
        &self,
        caller: &Caller,
        route: &str,
        ask: &RawValue,
    ) -> Reply<Box<RawValue>> {
        match route {
            SwitchRoute::NAME => SwitchRoute::reply(ask, |ask| self.turn(caller, ask)),
            HandInRoute::NAME => HandInRoute::reply(ask, |ask| self.review(caller, ask)),
            _ => StepRoute::reply(ask, |ask| self.step(caller, ask)),
        }
    }
}
