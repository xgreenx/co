//! co-cli's suite: each command as `co` takes it on its command line, on the binary or through the crate's company, and
//! the crates' layers. `update` is a program of its own, beside this folder: it runs a binary it has just written, which
//! Linux refuses while a child another test started still holds it open.

mod agent;
mod awaited;
mod chat_answers;
mod chat_members;
mod chat_news;
mod chat_released;
mod chat_tasks;
mod claude;
mod cli;
mod closed;
mod command;
mod company;
mod context;
mod cut;
#[cfg(target_os = "macos")]
mod daemon;
mod deciding;
mod desk;
mod done;
mod heard;
mod hearing;
mod held_but;
mod held_rows;
mod hold;
mod hook;
mod hook_notes;
mod knowledge;
// `.github/workflows/ci.yml` runs it by this name on every pull request.
mod labelled;
mod layers;
mod ledger;
mod lines;
mod listening;
mod long_run;
mod member;
mod merged;
mod misread;
mod msg;
mod note_reader;
mod one_order;
mod page;
mod parts;
mod plan_row;
mod plan_split;
mod pr;
mod propose;
mod publish;
mod push_stop;
mod queue;
mod ran;
mod renamed;
mod repaired;
mod resumer;
mod ring;
mod roles;
mod run;
mod settings;
mod shelf;
mod shims;
mod slack;
mod small;
mod staff;
mod stand_in;
mod task;
mod ten_rows;
#[cfg(target_os = "macos")]
mod trial;
mod triggers;
mod unlisted;
mod unwound;
mod watch;
mod whole_task;
mod word;
mod write;
