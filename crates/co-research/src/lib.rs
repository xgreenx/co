//! A research on which text makes an agent do better.
//!
//! Agents get the same cases by different arms, today's questions among them, and judges hold what each says against a
//! key written before. A [`Research`] is the folder of one; its [`Plan`] holds only once each question about it is
//! answered, since a table without one of them says nothing.

#![deny(dead_code)]
#![deny(missing_docs)]
#![deny(
    clippy::expect_used,
    clippy::panic,
    clippy::print_stderr,
    clippy::print_stdout,
    clippy::unwrap_used
)]

mod code;
mod config;
mod drawn;
mod folder;
mod hints;
mod judges;
mod lacks;
mod plan;
mod round;
mod run;
mod score;
mod seal;
mod table;
mod today;

pub use config::ResearchToml;
pub use drawn::{
    Drawn,
    Ended,
    RoundError,
    RoundFolder,
    Run,
};
pub use folder::{
    Research,
    ResearchError,
};
pub use hints::Hint;
pub use judges::{
    Judged,
    Left,
};
pub use lacks::{
    Lack,
    Lacks,
};
pub use plan::{
    Arm,
    Asks,
    BadName,
    BadPercent,
    Bar,
    Case,
    Design,
    Name,
    Percent,
    Plan,
};
pub use round::{
    Ask,
    Dollars,
    NoDollars,
    NoRound,
    Over,
    Part,
    Past,
    Price,
    Round,
    Shares,
};
pub use run::{
    ROUND,
    Ran,
    Ready,
    Start,
    WITHIN,
};
pub use score::{
    AnswerMark,
    JudgeAsk,
    KeyMark,
    NoMark,
    Unscored,
};
pub use seal::{
    Broken,
    Seal,
};
pub use table::{
    ArmLine,
    ArmScore,
    ArmStands,
    MarkedRun,
    RoundTable,
};
pub use today::Today;
