//! The watcher: the sources it hears from, the moves and notices it sends, and each member's next moves.

#![deny(dead_code)]
#![deny(missing_docs)]
#![deny(
    clippy::expect_used,
    clippy::panic,
    clippy::print_stderr,
    clippy::print_stdout,
    clippy::unwrap_used
)]

pub mod acted;
pub mod alertwatch;
pub mod alone;
pub mod alsochanged;
pub mod appapprovals;
pub mod approved;
pub mod authorless;
pub mod authors;
mod awaited;
mod broughtby;
pub mod callersindex;
pub mod calls;
pub mod checks;
pub mod clonetexts;
pub mod conflicts;
pub mod costs;
pub mod crowded;
mod day;
pub mod dayreader;
pub mod deadline;
pub mod deploys;
pub mod designasks;
pub mod designdrafts;
pub mod diskclean;
pub mod diskspace;
pub mod dockerkeep;
pub mod duty;
pub mod event;
pub mod fencetests;
pub mod firstlooks;
pub mod followmain;
pub mod githubcalls;
pub mod gripes;
pub mod guests;
pub mod headchecks;
pub mod hook;
pub mod hostedends;
pub mod kernel;
pub mod lastmerge;
pub mod leadlast;
pub mod leadless;
pub mod leftapprovals;
pub mod leftbranches;
pub mod leftcopies;
pub mod leftover;
pub mod leftrows;
pub mod lint_gaps;
pub mod lints;
pub mod listed;
pub mod looktells;
pub mod mainnames;
pub mod mergelooks;
pub mod moves;
pub mod next;
pub mod notesources;
pub mod offers;
pub mod oldsettings;
pub mod onduty;
pub mod openchanges;
pub mod openers;
pub mod overtime;
pub mod ownlogin;
pub mod ownmerges;
pub mod pace;
pub mod passedkeys;
pub mod placeline;
mod plain;
pub mod pointed;
pub mod power;
pub mod program;
pub mod prs;
pub mod published;
pub mod pushed;
pub mod queues;
pub mod quiet;
pub mod quote;
pub mod recalls;
pub mod recorded;
pub mod reminders;
pub mod request;
pub mod resolved;
pub mod ring;
pub mod ringing;
pub mod rounds;
pub mod rowfree;
pub mod rowruns;
mod rowtimes;
pub mod runends;
pub mod runqueue;
pub mod runsover;
pub mod runwatch;
pub mod safeguards;
pub mod selfmerge;
pub mod slots;
pub mod stages;
pub mod standings;
pub mod state;
pub mod stillneeded;
pub mod storelink;
pub mod stuck;
pub mod taken;
pub mod together;
pub mod toolless;
pub mod train;
pub mod tried;
pub mod turns;
pub mod unbegun;
pub mod unbuilt;
pub mod unjudged;
pub mod unnamed;
pub mod unreleased;
pub mod unsaid;
pub mod waiting;
pub mod watched;
pub mod watcher;
pub mod weekly;
mod worked;
