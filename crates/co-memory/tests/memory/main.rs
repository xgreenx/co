//! co-memory's suite: the fact store and its search, the queues of flagged and new memories, and the question a queue
//! asks a Claude model, driven through the crate's public types. No test here starts a process.

mod claude;
mod fact_file;
mod flag;
mod intake;
mod memory_queue;
mod search;
