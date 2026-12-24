//! co-core's suite of the types the other crates share: task ids and log lines, the build's files, the
//! stores' JSON, text, plans, verdicts and launchd's answers. `daemon_client` is a program of its
//! own, beside this folder: a child holds a copy of every file open in its parent until it execs, a listener among them.

mod acts;
mod at;
mod chat;
mod config;
mod corpus;
mod details;
mod env;
mod event;
mod git_dir;
mod git_object;
mod hook_room;
mod ids;
mod json;
mod launchd;
mod launcher;
mod leaving;
mod named;
mod plan;
mod pr_state;
mod process;
mod realpath;
mod refusal;
mod replace;
mod ruling;
mod sessions;
mod shlex;
mod slack;
mod subject;
mod template;
mod text;
mod there;
mod unwound;
mod verdict;
