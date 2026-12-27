//! co-command's suite: what co's shims for `gh` and `git` pass on, refuse and rewrite, and the sign-in a call runs with.
//! `timeout` is a program of its own, beside this folder: its code takes over its process's signals.

mod aws;
mod curl;
mod gh_login;
mod gh_text;
mod ghapp;
mod git;
mod handed;
mod laid;
mod lock;
mod names;
mod public;
mod push;
mod reads;
mod shim;
