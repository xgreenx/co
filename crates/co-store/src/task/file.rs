//! The files of a task's folder that carry a name of their own.

use std::fmt;

use crate::store::CURRENT;

/// A file of a task's folder. A PR's thread is no fixed one: [`Task::thread_path`](super::Task::thread_path) names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskFile {
    /// The task's log, whose name the message log's current file shares.
    Log,
    /// Its state for a reader on GitHub, which co writes with each event.
    Status,
    /// The owner's words.
    Intake,
    /// The rows, their owners and states.
    Plan,
    /// What was found out before the plan.
    Discovery,
    /// Who could attack it, and how.
    ThreatModel,
    /// What it must be able to do, a line a feature.
    Spec,
    /// The questions to the owner.
    Questions,
    /// The decisions that hold for it.
    Decisions,
    /// What its meetings said.
    Meetings,
    /// What members in a vendor's CLI spent on it before their launchers recorded it, counted from the CLI's own store.
    ApiHistory,
    /// What its pull requests' authors were asked and answered, and how a reviewer judged each answer, for all of them in
    /// one file; a pull request with a file of its own under `answers/` is read from that one.
    Answers,
    /// In which steps each row of the plan is built, and which are done.
    Steps,
}

impl TaskFile {
    /// Which closed part of a task's log `name` is, `events-0001.jsonl`: 1; none for any other file.
    pub fn log_part(name: &str) -> Option<u64> {
        let number = name.strip_prefix("events-")?.strip_suffix(".jsonl")?;
        let digits = number.bytes().all(|byte| byte.is_ascii_digit());
        digits.then(|| number.parse().ok()).flatten()
    }

    /// The name of the closed part `number` of a task's log.
    pub(crate) fn part_name(number: u64) -> String {
        format!("events-{number:04}.jsonl")
    }

    /// Its name in the task's folder.
    pub const fn name(self) -> &'static str {
        match self {
            TaskFile::Log => CURRENT,
            TaskFile::Status => "status.md",
            TaskFile::Intake => "intake.md",
            TaskFile::Plan => "plan.md",
            TaskFile::Discovery => "discovery.md",
            TaskFile::ThreatModel => "threat-model.md",
            TaskFile::Spec => "spec.md",
            TaskFile::Questions => "questions.md",
            TaskFile::Decisions => "decisions.md",
            TaskFile::Meetings => "meetings.md",
            TaskFile::ApiHistory => "api-history.jsonl",
            TaskFile::Answers => "answers.jsonl",
            TaskFile::Steps => "steps.jsonl",
        }
    }
}

impl fmt::Display for TaskFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}
