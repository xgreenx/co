//! co-cli's suite: each command as `co` takes it on its command line, on the binary or through the crate's company, and
//! the crates' layers. Four files are programs of their own, beside this folder: `context`, `daemon` and `hearing` start
//! their own binary again at a named entry point, and `update` runs a binary it has just written, which Linux refuses
//! while a child another test started still holds it open.

mod agent;
mod awaited;
mod check;
mod cli;
mod command;
mod company;
mod cut;
mod desk;
mod fidelity;
mod heard;
mod hold;
mod hook;
mod hook_notes;
mod intake;
mod knowledge;
mod layers;
mod ledger;
mod lines;
mod memory;
mod msg;
mod note_reader;
mod pr;
mod propose;
mod publish;
mod queue;
mod rank;
mod resumer;
mod retired;
mod ring;
mod roles;
mod shims;
mod staff;
mod stand_in;
mod triggers;
mod watch;
mod write;
