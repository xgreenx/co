//! The numbers of the open tasks: kept while a task is open, freed when it closes, the same from the same log.

use co_core::{Body, Created, Event};
use co_fixtures::tasks::step;
use co_store::numbers::Numbers;
use co_store::task::{Step, Task};

const MANAGER: &str = "local_manager";

/// A task's log as the manager writes it.
struct Log {
    id: &'static str,
    events: Vec<Event>,
}

impl Log {
    /// The task `id`, created at `at`, an `HH:MM:SS` of one day.
    fn created(id: &'static str, at: &str) -> Log {
        let created = Created {
            title: format!("Task {id}"),
            repos: Vec::new(),
        };
        let mut log = Log { id, events: Vec::new() };
        log.write(at, created.into());
        log
    }

    /// The task moves to `to` at `at`.
    fn stepped(mut self, at: &str, to: Step) -> Log {
        self.write(at, step(to, ""));
        self
    }

    fn write(&mut self, at: &str, body: Body) {
        self.events.push(Event {
            at: format!("2026-12-25T{at}+00:00").parse().expect("a time"),
            session: MANAGER.to_owned(),
            body,
        });
    }

    fn task(&self) -> Task {
        Task::fold(self.id, self.events.clone()).expect("a task")
    }
}

/// The number of each task of `logs`, in their order; none for a closed one.
fn numbers(logs: &[Log]) -> Vec<Option<usize>> {
    let tasks: Vec<Task> = logs.iter().map(Log::task).collect();
    let numbers = Numbers::of(&tasks);
    logs.iter().map(|log| numbers.number(log.id)).collect()
}

/// Break: number the open tasks by their place in the list, and the third takes the closed one's number.
#[test]
fn a_task_that_closes_leaves_the_others_their_numbers() {
    let logs = [
        Log::created("T-0001", "10:00:00").stepped("11:00:00", Step::Done),
        Log::created("T-0002", "10:01:00"),
        Log::created("T-0003", "10:02:00"),
    ];
    assert_eq!(numbers(&logs), [None, Some(1), Some(2)]);
}

/// Break: give a new task the count of those open, and it shares a number with the last one.
#[test]
fn the_next_new_task_takes_the_freed_number() {
    let logs = [
        Log::created("T-0001", "10:00:00").stepped("11:00:00", Step::Done),
        Log::created("T-0002", "10:01:00"),
        Log::created("T-0003", "12:00:00"),
    ];
    assert_eq!(numbers(&logs), [None, Some(1), Some(0)]);
}

/// Break: sort the moves by time alone, unstably, and the two may swap their numbers between two workings-out.
#[test]
fn two_tasks_opened_in_the_same_second_are_told_apart_by_their_ids() {
    let logs = [Log::created("T-0002", "10:00:00"), Log::created("T-0001", "10:00:00")];
    assert_eq!(numbers(&logs), [Some(1), Some(0)]);
}

/// Break: forget the number a task held, and the one opened again takes the lowest free.
#[test]
fn a_task_opened_again_takes_its_old_number_where_it_is_free() {
    let logs = [
        Log::created("T-0001", "10:00:00"),
        Log::created("T-0002", "10:01:00")
            .stepped("11:00:00", Step::Done)
            .stepped("13:00:00", Step::Execution),
        Log::created("T-0003", "10:02:00").stepped("12:00:00", Step::Done),
    ];
    assert_eq!(numbers(&logs), [Some(0), Some(1), None]);
}

/// Break: take the old number without asking whether it is free, and two open tasks share it.
#[test]
fn a_task_opened_again_takes_the_lowest_free_number_where_its_old_one_is_held() {
    let logs = [
        Log::created("T-0001", "10:00:00")
            .stepped("11:00:00", Step::Done)
            .stepped("13:00:00", Step::Execution),
        Log::created("T-0002", "12:00:00"),
    ];
    assert_eq!(numbers(&logs), [Some(1), Some(0)]);
}
