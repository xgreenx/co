//! The company's application in Slack: the connection its events come through, who is in a place, and the record of
//! each message. Slack is asked with the tokens in the application's own folder, and nobody else reads that folder.

#![deny(dead_code)]
#![deny(missing_docs)]
#![deny(
    clippy::expect_used,
    clippy::panic,
    clippy::print_stderr,
    clippy::print_stdout,
    clippy::unwrap_used
)]

mod attendant;
mod book;
mod call;
mod context;
mod door;
mod event;
mod files;
mod link;
mod mind;
mod missed;
mod news;
mod place;
mod queue;
mod record;
mod room;
mod run;
mod say;
mod settings;
mod socket;
mod team;
mod thread;
mod words;

pub use attendant::{
    Attendant,
    Unsettled,
};
pub use book::{
    Book,
    BookError,
    Noted,
};
pub use call::{
    APP_TOKEN,
    BOT_TOKEN,
    Slack,
    SlackCallError,
    SlackHost,
    SlackSelf,
    SlackToken,
};
pub use context::{
    Before,
    ChatContext,
    SaidBefore,
    Seen,
    TalkBefore,
    Threaded,
};
pub use door::{
    AskRoute,
    CancelRoute,
    Cancels,
    Door,
    Doorkeeper,
    ForgottenRoute,
    ForgottenTalkRoute,
    HandRoute,
    NEWS_WAIT,
    NewsRoute,
    RulesRoute,
    SettingsRoute,
    ShelfRoute,
    WhichForgottenRoute,
};
pub use event::{
    Heard,
    Ignored,
};
pub use files::SlackFile;
pub use link::SlackLink;
pub use mind::{
    ChatQuestion,
    Mind,
};
pub use missed::MISSED;
pub use news::NEWS;
pub use place::{
    SlackChannel,
    SlackPlace,
};
pub use record::{
    ChatRecord,
    ChatRecordError,
    ChatStep,
};
pub use room::Room;
pub use run::Patience;
pub use say::{
    Spot,
    Unsaid,
    Utterance,
};
pub use settings::{
    ManagerReads,
    SlackAnswers,
    SlackGrant,
    SlackLimits,
    SlackRight,
    SlackSettings,
    SlackStanding,
};
pub use socket::{
    Connection,
    ConnectionError,
    Delivery,
    Pushed,
};
pub use team::{
    Asked,
    Cancelled,
    ChatAsker,
    ChatTask,
    Handover,
    News,
    NewsId,
    NewsKind,
    QuestionNews,
    QuestionNewsKind,
    TaskNews,
    TaskNewsKind,
    Team,
    TeamQuestion,
    TeamShut,
};
pub use thread::{
    Remark,
    Speaker,
    Talk,
};
pub use words::ChatWords;
