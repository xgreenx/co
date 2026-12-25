//! co-watch's suite: the watcher's loop, its deadlines, the kernel's file and process events, log tails, the state
//! file and the ringer's, the alert watch and its quotes, the run watch, the daemon's timed duties, the safeguard stops
//! duty, the store link duty, the drill duty, the disk space and power duties, the weekly budget's, the plans' due
//! rows, the merges by themselves, the reminders, the weekly runs, the company's own checks, the approved PRs still open, the PRs that conflict, the board's PRs, the
//! webhook listener, and how a request is read and answered, driven through the crate's public types.

mod alerts;
mod approved;
mod authorless;
mod calls;
mod checks;
mod conflicts;
mod daemoncost;
mod deadline;
mod deploys;
mod diskspace;
mod dockerkeep;
mod dockertests;
mod drillwatch;
mod duerows;
mod duties;
mod headchecks;
mod hook;
mod judge;
mod kernel;
mod lastmerge;
mod leadlast;
mod leadless;
mod leftapprovals;
mod moves;
mod next;
mod notesources;
mod notices;
mod offers;
mod opening;
mod pace;
mod passedkeys;
mod power;
mod prs;
mod published;
mod quiet;
mod quote;
mod refusals;
mod reminders;
mod renamed;
mod request;
mod resolved;
mod ring;
mod ringer;
mod rowfree;
mod runends;
mod runqueue;
mod runs;
mod safeguards;
mod selfmerge;
mod state;
mod stillneeded;
mod storelink;
mod stuck;
mod toolless;
mod tried;
mod trunk;
mod unbegun;
mod unjudged;
mod unnamed;
mod versions;
mod watcher;
mod weekly;
