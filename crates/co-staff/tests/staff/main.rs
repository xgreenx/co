//! co-staff's suite: the staff's agents, cards and sessions, and a stopped session resumed. `launcher`, whose tests take
//! a lock without waiting, and `wake`, which starts its own binary again at a named entry point, are programs of their
//! own, beside this folder: a child another test starts holds a copy of every file open in its parent until it execs.

mod agent;
mod card;
mod doorbell;
mod list;
mod profile;
mod resume;
