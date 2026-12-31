//! The one door between the application and the team: the calls that pass it, the application's end of it, and who may
//! knock.

use std::{
    fmt::Display,
    str::FromStr as _,
    sync::{
        Arc,
        Mutex,
    },
    time::Duration,
};

use co_core::{
    ChatMessage,
    CommandRunner,
    LaunchdJob,
    Pid,
    Whole as _,
    daemon::{
        Caller,
        Daemon,
        Handler,
        Reply,
        Route,
        Unanswered,
        ask,
    },
};
use co_reader::Shelf;
use serde::{
    Deserialize,
    Serialize,
};
use serde_json::value::RawValue;

use crate::{
    context::TalkBefore,
    settings::SlackSettings,
    team::{
        Asked,
        Cancelled,
        ChatAsker,
        ChatTask,
        Handover,
        News,
        NewsId,
        Team,
        TeamQuestion,
        TeamShut,
    },
};

/// How long the team has for an answer it need not wait for.
const ANSWER: Duration = Duration::from_secs(60);
/// How long the team waits for news before it answers that there is none.
pub const NEWS_WAIT: Duration = Duration::from_secs(300);

/// The settings, as the text of their file.
pub struct SettingsRoute;

impl Route for SettingsRoute {
    const NAME: &'static str = "slack.settings";
    type Ask = ();
    type Answer = String;
    const WRITES: bool = false;
}

/// What an answer keeps to.
pub struct RulesRoute;

impl Route for RulesRoute {
    const NAME: &'static str = "slack.rules";
    type Ask = ();
    type Answer = String;
    const WRITES: bool = false;
}

/// What answers are drawn from.
pub struct ShelfRoute;

impl Route for ShelfRoute {
    const NAME: &'static str = "slack.shelf";
    type Ask = ();
    type Answer = Shelf;
    const WRITES: bool = false;
}

/// Whether one of some messages is forgotten.
pub struct ForgottenRoute;

impl Route for ForgottenRoute {
    const NAME: &'static str = "slack.forgotten";
    type Ask = Vec<ChatMessage>;
    type Answer = bool;
    const WRITES: bool = false;
}

/// Which of some messages are forgotten.
pub struct WhichForgottenRoute;

impl Route for WhichForgottenRoute {
    const NAME: &'static str = "slack.which_forgotten";
    type Ask = Vec<ChatMessage>;
    type Answer = Vec<ChatMessage>;
    const WRITES: bool = false;
}

/// Whether a message of the talk before another is forgotten.
pub struct ForgottenTalkRoute;

impl Route for ForgottenTalkRoute {
    const NAME: &'static str = "slack.forgotten_talk";
    type Ask = TalkBefore;
    type Answer = bool;
    const WRITES: bool = false;
}

/// Somebody's words for the team. The same message has the same answer each time, so a call that was cut is made again.
/// Once it is forgotten the answer is none.
pub struct HandRoute;

impl Route for HandRoute {
    const NAME: &'static str = "slack.hand";
    type Ask = ChatTask;
    type Answer = Option<Handover>;
    const WRITES: bool = false;
}

/// Somebody's question for the team. The same message has the same answer each time, as [`HandRoute`]'s words do.
pub struct AskRoute;

impl Route for AskRoute {
    const NAME: &'static str = "slack.ask";
    type Ask = TeamQuestion;
    type Answer = Option<Asked>;
    const WRITES: bool = false;
}

/// The wish to cancel a task.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cancels {
    /// The message that gave it.
    pub task: ChatMessage,
    /// Who wants it.
    pub by: ChatAsker,
}

/// Cancels a task. The same wish has the same answer each time, as [`HandRoute`]'s words do.
pub struct CancelRoute;

impl Route for CancelRoute {
    const NAME: &'static str = "slack.cancel";
    type Ask = Cancels;
    type Answer = Cancelled;
    const WRITES: bool = false;
}

/// The news after a number, none after [`NEWS_WAIT`] without any.
pub struct NewsRoute;

impl Route for NewsRoute {
    const NAME: &'static str = "slack.news";
    type Ask = Option<NewsId>;
    type Answer = Vec<News>;
    const WRITES: bool = false;
}

/// The team as the application reaches it, over the door's socket.
pub struct Door<D> {
    socket: D,
    /// The last settings that read, with their text.
    settings: Mutex<Option<(String, Arc<SlackSettings>)>>,
}

impl<D: Daemon> Door<D> {
    /// The door at `socket`.
    pub fn at(socket: D) -> Door<D> {
        Door {
            socket,
            settings: Mutex::default(),
        }
    }

    fn call<R: Route>(
        &self,
        asked: &R::Ask,
        deadline: Duration,
    ) -> Result<R::Answer, TeamShut> {
        ask::<R>(&self.socket, asked, deadline).map_err(TeamShut::from)
    }
}

impl From<Unanswered> for TeamShut {
    fn from(unanswered: Unanswered) -> TeamShut {
        TeamShut(unanswered.to_string())
    }
}

impl<D: Daemon + Send + Sync> Team for Door<D> {
    /// The settings as they are now. Where their text does not read here, the last that did stand.
    fn settings(&self) -> Result<Arc<SlackSettings>, TeamShut> {
        let text = self.call::<SettingsRoute>(&(), ANSWER)?;
        let mut last = self.settings.lock().whole();
        if let Some((read, settings)) = &*last
            && *read == text
        {
            return Ok(Arc::clone(settings));
        }
        match (SlackSettings::from_str(&text), &*last) {
            (Ok(settings), _) => {
                let settings = Arc::new(settings);
                *last = Some((text, Arc::clone(&settings)));
                Ok(settings)
            }
            (Err(error), Some((_, settings))) => {
                tracing::warn!(%error, "the settings do not read; the last that did stand");
                Ok(Arc::clone(settings))
            }
            (Err(error), None) => {
                Err(TeamShut(format!("its settings do not read: {error}")))
            }
        }
    }

    fn shelf(&self) -> Result<Arc<Shelf>, TeamShut> {
        self.call::<ShelfRoute>(&(), ANSWER).map(Arc::new)
    }

    fn rules(&self) -> Result<Arc<str>, TeamShut> {
        self.call::<RulesRoute>(&(), ANSWER).map(Arc::from)
    }

    fn hand(&self, task: &ChatTask) -> Result<Option<Handover>, TeamShut> {
        self.call::<HandRoute>(task, ANSWER)
    }

    fn ask(&self, question: &TeamQuestion) -> Result<Option<Asked>, TeamShut> {
        self.call::<AskRoute>(question, ANSWER)
    }

    fn cancel(&self, task: &ChatMessage, by: &ChatAsker) -> Result<Cancelled, TeamShut> {
        let cancels = Cancels {
            task: task.clone(),
            by: by.clone(),
        };
        self.call::<CancelRoute>(&cancels, ANSWER)
    }

    fn forgot_any(&self, messages: &[ChatMessage]) -> Result<bool, TeamShut> {
        self.call::<ForgottenRoute>(&messages.to_vec(), ANSWER)
    }

    fn forgotten(&self, messages: &[ChatMessage]) -> Result<Vec<ChatMessage>, TeamShut> {
        self.call::<WhichForgottenRoute>(&messages.to_vec(), ANSWER)
    }

    fn forgot_talk(&self, talk: &TalkBefore) -> Result<bool, TeamShut> {
        self.call::<ForgottenTalkRoute>(talk, ANSWER)
    }

    fn news(&self, after: Option<NewsId>) -> Result<Vec<News>, TeamShut> {
        loop {
            let news = self.call::<NewsRoute>(&after, NEWS_WAIT + ANSWER)?;
            if !news.is_empty() {
                return Ok(news);
            }
        }
    }
}

/// Answers for the application alone: the process that launchd runs under its label. Everybody else is refused,
/// whichever program they run.
pub struct Doorkeeper<H, R> {
    /// The label of the application's job.
    pub label: String,
    /// What asks launchd.
    pub runner: R,
    /// Who answers it.
    pub handler: H,
}

impl<H, R: CommandRunner> Doorkeeper<H, R> {
    /// Why `caller` may not knock; none for the application.
    fn refuses(&self, caller: &Caller) -> Option<String> {
        let refused = |why: &dyn Display| {
            Some(format!("this door is for {} alone: {why}", self.label))
        };
        match (LaunchdJob { label: &self.label }).pid(&self.runner) {
            Ok(Some(running)) if running == Pid(caller.pid) => None,
            Ok(Some(_)) => refused(&"launchd runs another process for it"),
            Ok(None) => refused(&"launchd runs no process for it"),
            Err(error) => refused(&error),
        }
    }
}

impl<H: Handler, R: CommandRunner + Send + Sync> Handler for Doorkeeper<H, R> {
    fn routes(&self) -> &'static [&'static str] {
        self.handler.routes()
    }

    fn handle(
        &self,
        caller: &Caller,
        route: &str,
        ask: &RawValue,
    ) -> Reply<Box<RawValue>> {
        match self.refuses(caller) {
            Some(why) => {
                tracing::warn!(
                    pid = caller.pid,
                    route,
                    "a call at the application's door was refused: {why}"
                );
                Reply::Refused(why)
            }
            None => self.handler.handle(caller, route, ask),
        }
    }
}
