//! Task actions: assignments, plan rows, routes, steps, PR links, verdicts and blocks.

#![deny(dead_code)]
#![deny(missing_docs)]
#![deny(
    clippy::expect_used,
    clippy::panic,
    clippy::print_stderr,
    clippy::print_stdout,
    clippy::unwrap_used
)]

pub mod action;
pub mod ahead;
pub mod allowance;
mod answered;
pub mod answers;
pub mod approvers;
pub mod asked_row;
pub mod at_rest;
pub mod at_work;
mod back;
pub mod before_code;
pub mod beside;
pub mod block;
pub mod bonds;
pub mod by_itself;
pub mod change;
pub mod chats;
pub mod company;
pub mod crew_now;
pub mod crowd;
pub mod decided;
pub mod design;
pub mod diff;
pub mod differs;
mod features;
pub mod fence;
pub mod findings;
pub mod finish;
pub mod form;
pub mod free;
pub mod fresh;
pub mod handed;
pub mod hands;
pub mod helped;
pub mod hindsight;
pub mod holds;
pub mod joined;
pub mod kept;
pub mod keptanswers;
pub mod known;
pub mod lacks;
pub mod last_look;
pub mod last_row;
mod layout;
pub mod learned;
pub mod leave;
pub mod leftover;
mod lifts;
mod lines;
pub mod link;
pub mod lints_pass;
pub mod live;
pub mod look;
pub mod member_now;
pub mod merge;
mod near_tasks;
pub mod new_features;
pub mod news;
pub mod next_piece;
pub mod offer;
pub mod opened;
pub mod order;
pub mod outside;
pub mod overlooked;
pub mod own_piece;
pub mod owners_yes;
mod parts;
pub mod plain;
pub mod plan;
pub mod plan_row;
pub mod pr_row;
pub mod press;
pub mod program;
pub mod push;
pub mod reading;
pub mod reply;
pub mod round;
pub mod scope;
pub mod sets;
pub mod settled;
pub mod shape;
pub mod split;
pub mod state;
pub mod step;
pub mod steps;
pub mod summary;
pub mod take;
pub mod tell;
pub mod tested;
pub mod theirs;
pub mod untaken;
pub mod verdict;
pub mod versions;
pub mod wanted;
pub mod worded;
