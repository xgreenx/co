//! co-core's suite of the types the other crates share: task ids and log lines, the build's files, the
//! stores' JSON, text and launchd's answers. `daemon_client` is a program of its
//! own, beside this folder: a child holds a copy of every file open in its parent until it execs, a listener among them.

mod acts;
mod ancestry;
mod at;
mod change_notes;
mod chat;
mod company;
mod config;
mod copy_files;
mod corpus;
mod details;
mod env;
mod event;
mod file_stamp;
mod git_dir;
mod globs;
mod group;
mod hook_room;
mod https_address;
mod ids;
mod json;
mod launchd;
mod launcher;
mod live;
mod memory;
mod named;
mod noted;
mod others;
mod point;
mod pr_state;
mod process;
mod realpath;
mod refusal;
mod replace;
mod ruling;
mod sessions;
mod solidity;
mod steady;
mod subject;
mod test_command;
mod test_folder;
mod test_path;
mod text;
mod there;
