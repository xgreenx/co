//! co-store's suite: the tasks' logs, the roster and the message log as the store's branch holds them, each write as
//! one commit, and what the board, the queues and the lookups fold from them. The publisher's tests are a program of
//! their own, beside this folder: they take its lock without waiting, and a child another test starts holds a copy of
//! that lock's file until it execs.

mod action;
mod alone;
mod assignments;
mod back;
mod beside;
mod board;
mod by_id;
mod callers;
mod clock;
mod copy;
mod directory;
mod goal;
mod guard;
mod handed;
mod hooks;
mod index;
mod journal;
mod linked_request;
mod log;
mod look;
mod mark;
mod needed;
mod orbit;
mod order;
mod origin;
mod owners;
mod plan;
mod plan_one_row;
mod query;
mod queue;
mod recalls;
mod renamed;
mod repository;
mod roster;
mod settings;
mod shares;
mod size;
mod snapshot;
mod stage;
mod steps;
mod tasks;
mod template;
mod together;
mod tried;
mod turns;
mod waits;
mod write;
