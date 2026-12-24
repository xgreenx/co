//! co-cli's suite: each command as `co` takes it on its command line, on the binary or through the crate's company, and
//! the crates' layers. Four files are programs of their own, beside this folder: `context`, `daemon` and `hearing` start
//! their own binary again at a named entry point, and `update` runs a binary it has just written, which Linux refuses
//! while a child another test started still holds it open.

mod agent;
mod awaited;
mod chat_answers;
mod chat_members;
mod chat_news;
mod chat_released;
mod chat_tasks;
mod cli;
mod closed;
mod command;
mod company;
mod cut;
mod desk;
mod heard;
mod hold;
mod hook;
mod hook_notes;
mod knowledge;
// `.github/workflows/ci.yml` runs it by this name on every pull request.
mod layers;
mod ledger;
mod lines;
mod listening;
mod merged;
mod misread;
mod msg;
mod note_reader;
mod page;
mod pr;
mod propose;
mod publish;
mod queue;
mod repaired;
mod resumer;
mod ring;
mod roles;
mod run;
mod settings;
mod shelf;
mod shims;
mod slack;
mod staff;
mod stand_in;
mod task;
mod triggers;
mod watch;
mod word;
mod write;
