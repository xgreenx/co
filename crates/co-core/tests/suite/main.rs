//! co-core's suite of the types the other crates share: task ids and log lines, the build's files, the
//! stores' JSON, text, plans, verdicts and launchd's answers. The tests of the daemon's client, of real
//! processes and of signals are programs of their own, beside this folder: a child holds a copy of every file open in
//! its parent until it execs, a listener among them, and some of them start their own binary again at an entry point
//! named on its command line.

mod acts;
mod at;
mod buttons;
mod chat;
mod config;
mod corpus;
mod details;
mod event;
mod git_dir;
mod hook_room;
mod ids;
mod json;
mod lanes;
mod launchd;
mod launcher;
mod leaving;
mod line;
mod plan;
mod pr_state;
mod realpath;
mod refusal;
mod replace;
mod ruling;
mod sessions;
mod shlex;
mod slack;
mod subject;
mod text;
mod there;
mod verdict;
