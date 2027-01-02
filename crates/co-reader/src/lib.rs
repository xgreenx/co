//! The reader of one note: a read-only Claude session whose only tools are fixed look-ups in the company's
//! repositories, the owner's decisions, the commands' help and pull requests. It says whether a member who follows the
//! note today is led right, or in one sentence why not. A second reader has no tool at all: it turns a visitor's bug
//! report into fixed fields. A third says whether a message gives a task or asks a question, and a fourth answers the
//! question, by look-ups of its own over listed sources and by the files sent with it. A fifth says of a picture or a PDF
//! whether it shows a credential. A sixth has no tool either and reads what the company said in a
//! day. A seventh, without one too, says whether somebody can use a decision of the owner's again. An
//! eighth, without one too, says where a row of a plan would come out otherwise than the owner's words.

#![deny(dead_code)]
#![deny(missing_docs)]
#![deny(
    clippy::expect_used,
    clippy::panic,
    clippy::print_stderr,
    clippy::print_stdout,
    clippy::unwrap_used
)]

mod asks;
mod clean;
mod config;
mod day;
mod decided;
mod files;
mod keys;
mod layout;
mod leaving;
mod look;
mod order;
mod pages;
mod picture;
mod plain;
mod programs;
mod reading;
mod reply;
mod report;
mod screen;
mod server;
mod session;
mod sites;
mod source;
mod sources;
mod weigh;

pub use asks::{
    Answerer,
    Ask,
    AskError,
    Written,
};
pub use config::{
    DayToml,
    DecidedToml,
    FILE,
    ReaderToml,
};
pub use day::{
    CharacterPrice,
    Day,
    DayReader,
    DayText,
    Read,
    Row,
    Voice,
};
pub use decided::{
    AskedFeature,
    Decided,
    Draft,
    Reuse,
};
pub use files::{
    Allowance,
    FileBytes,
    FileContent,
    FilesTold,
    GivenFile,
    LeftOut,
};
pub use keys::Key;
pub use layout::{
    Layout,
    Look,
    Piece,
    Run,
};
pub use leaving::{
    Leaving,
    Proof,
    Stays,
};
pub use look::{
    Call,
    LookError,
    World,
};
pub use order::Ordered;
pub use plain::PlainCall;
pub use programs::Programs;
pub use reading::{
    Answer,
    Change,
    Check,
    EventIs,
    Hit,
    Judged,
    Mended,
    Session,
    Unproved,
    Verdict,
};
pub use reply::{
    Asking,
    Earlier,
    Replied,
    Reply,
    ReplyError,
};
pub use report::{
    FieldList,
    NOT_SAID,
    ReportError,
    ReportReader,
    Summary,
    Told,
};
pub use screen::Screen;
pub use server::{
    Looks,
    Server,
};
pub use session::{
    API_KEY,
    ApiKey,
    Asked,
    NoApiKey,
    Opened,
    Payer,
    ReadError,
    Reader,
};
pub use sites::{
    NoSite,
    OwnSites,
};
pub use source::{
    SlackLevel,
    SlackOpen,
    SlackRevision,
    SlackSource,
};
pub use sources::{
    Files,
    Page,
    ReadVersion,
    Request,
    Shelf,
    ShelfLooks,
};
