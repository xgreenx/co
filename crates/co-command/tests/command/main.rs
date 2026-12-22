//! co-command's suite: what co's shims for `gh` and `git` pass on, refuse and rewrite, and the sign-in a call runs with.
//! Two are programs of their own, beside this folder: `ghapp`, which starts its own binary again at a named entry point,
//! and `timeout`, whose code takes over its process's signals.

mod gh_login;
mod gh_text;
mod git;
mod public;
mod shim;
