//! What a member can take now, what each has to do, and who changes the same code as what it took, as the daemon answers them from what it
//! keeps.

use std::{
    collections::BTreeMap,
    fmt::Write as _,
    path::PathBuf,
    sync::Arc,
};

use co_core::{
    CompanyRoles,
    Doing,
    DoingRoute,
    Refusal,
    Subject,
    daemon::{
        CountsHeld,
        Holds,
        HoldsRoute,
        Serves,
    },
};
use co_github::MainRow;
use co_messages::answer::{
    Answer,
    Asking,
};
use co_review::free::FreeRoute;
use co_store::{
    action::{
        ChatsRoute,
        InChat,
    },
    roster::Session,
    task::Tasks as _,
};
use co_watch::{
    alsochanged::{
        AlsoChanged,
        AlsoChangedRoute,
        Author,
        NamedFiles,
    },
    standings::OpenRequests,
};

use super::{
    moving::Moving,
    pressing::LiveLooks,
};

/// The free rows of the member that asks.
pub struct Free {
    /// The company over the daemon's mailroom.
    pub looks: LiveLooks,
    /// What moves the members' rows on.
    pub moving: Moving,
}

impl Answer<FreeRoute> for Free {
    fn answer(&self, asking: &Asking, (): ()) -> Result<String, Refusal> {
        let set = self.looks.settings();
        let mut company = self.looks.company(&set);
        company.session = Session {
            id: asking.member.as_str().to_owned(),
            claude: None,
        };
        let roster = company.store.roster()?;
        let member = company.standing(&roster)?;
        let free = company.free_rows(member, &self.moving.of(member)?)?;
        let role = CompanyRoles::position_of(&member.role);
        let mut waiting = String::new();
        for one in self.looks.unrun_research() {
            if one.action.role.as_str() == role
                && self.looks.may_answer(&one, &member.session, &roster)?
            {
                let _ = write!(waiting, "\n- {}", one.action);
            }
        }
        Ok(match waiting.is_empty() {
            true => free.to_string(),
            false => format!(
                "{free}\nQuestions wait for your role. `co` brings a chat with no work to the conversation of each by itself. \
                 Where a command in the background keeps yours, `co take <the question's place>` takes one on here:{waiting}"
            ),
        })
    }
}

/// What each member of the staff has to do now.
pub struct EachDoing {
    /// The company over the daemon's mailroom.
    pub looks: LiveLooks,
}

impl Serves for EachDoing {
    type Route = DoingRoute;
    type Error = Refusal;

    fn serve(&self, (): ()) -> Result<BTreeMap<String, Doing>, Refusal> {
        let set = self.looks.settings();
        let company = self.looks.company(&set);
        let roster = company.store.reading().roster()?;
        let each = company.each_now(&roster)?.into_iter();
        Ok(each.map(|(session, now)| (session, now.doing())).collect())
    }
}

/// What the chat of each member of the staff holds.
pub struct EachChat {
    /// The company over the daemon's mailroom.
    pub looks: LiveLooks,
}

impl Serves for EachChat {
    type Route = ChatsRoute;
    type Error = Refusal;

    fn serve(&self, (): ()) -> Result<BTreeMap<String, InChat>, Refusal> {
        let set = self.looks.settings();
        let company = self.looks.company(&set);
        let roster = company.store.reading().roster()?;
        Ok(company.chats(&roster)?)
    }
}

/// The requests under review that change functions of the files a member's rows name.
pub struct AlsoChanges {
    /// The company over the daemon's mailroom, which knows whose each request is.
    pub looks: LiveLooks,
    /// What GitHub last told of the open requests.
    pub standings: Arc<OpenRequests>,
    /// The folder below which the traces of each are kept.
    pub state: PathBuf,
}

impl Answer<AlsoChangedRoute> for AlsoChanges {
    fn answer(&self, _: &Asking, named: NamedFiles) -> Result<AlsoChanged, Refusal> {
        let found = named.also_changed(&*self.standings, &self.state)?;
        if found.0.is_empty() {
            return Ok(found);
        }
        let set = self.looks.settings();
        let company = self.looks.company(&set);
        let (tasks, roster) = (company.store.tasks()?, company.store.roster()?);
        let ahead = MainRow::told_ahead(&set.build)?;
        let found = found.suggested(&ahead, &set.config.approvals.merge);
        Ok(found.by_others(&named.taker, |request| {
            let task = tasks.task_of(&Subject::from(request))?;
            let session = task.self_reviewer(request)?;
            let name = task.name_of(session, &roster);
            Some(Author { session, name })
        }))
    }
}

/// Answers what the daemon keeps in memory now, each kept table counted only when asked.
pub struct TellsHeld {
    /// What GitHub last told of the open requests, whose file diffs are the table it counts.
    pub standings: Arc<OpenRequests>,
}

impl Serves for TellsHeld {
    type Route = HoldsRoute;
    type Error = Refusal;

    fn serve(&self, (): ()) -> Result<Holds, Refusal> {
        Ok(Holds::of(&[&*self.standings as &dyn CountsHeld]))
    }
}
