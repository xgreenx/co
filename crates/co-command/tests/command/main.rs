//! co-command's suite: what co's shims for `gh` and `git` pass on, refuse and rewrite, the sign-in a call runs with, and
//! cargo's packages as a locked command meets them.
//! `timeout` is a program of its own, beside this folder: its code takes over its process's signals.

mod aws;
mod count;
mod curl;
mod gh_login;
mod gh_text;
mod ghapp;
mod git;
mod handed;
mod laid;
mod lock_start;
mod lock_vars;
mod names;
mod packages;
mod public;
mod push;
mod reads;
mod sandbox {
    mod lock;
    mod own;
}
mod shim;
