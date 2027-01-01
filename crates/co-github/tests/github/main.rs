//! co-github's suite: the calls co makes through `gh`, GitHub's answers as co reads them, and what co decides from them
//! about checks, workflow runs and carried approvals.

mod act;
mod action_file;
mod activity;
mod acts_folder;
mod apart;
mod by_daemon;
mod carry;
mod carry_warnings;
mod checked;
mod company_approval;
mod connection;
mod copies;
mod counts;
mod doers;
mod fake;
mod form;
mod found;
mod gh;
mod logins;
mod mirror;
mod object;
mod pin;
mod queries;
mod reader;
mod runs;
mod second_look;
mod touched;
mod without_app;

use co_core::{
    Repo,
    Sha,
};

/// The repository `name` names.
fn repo(name: &str) -> Repo {
    name.parse().expect("a repo")
}

/// The commit `text` names.
fn sha(text: &str) -> Sha {
    text.parse().expect("a sha")
}
