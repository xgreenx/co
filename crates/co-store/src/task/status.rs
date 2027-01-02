//! `status.md`: a task's state for a reader on GitHub.

use std::{
    collections::BTreeMap,
    fmt,
};

use crate::Mover;
use co_core::{
    At,
    Cell as _,
    ChangeName,
    NamesChange,
    PrHelped,
    PullRequestRef,
    Routing,
    ShortSha,
    Subject,
};
use indexmap::IndexSet;

use super::{
    ByThread,
    Carries,
    Task,
};

impl Task {
    /// A change's review thread inside its task folder: `threads/C-<n>.md`, a PR's `threads/<owner>-<repo>-<n>.md`.
    pub fn thread_path(name: &impl NamesChange) -> String {
        match name.name() {
            ChangeName::Number(number) => format!("threads/{number}.md"),
            ChangeName::PullRequest(PullRequestRef { repo, number }) => {
                format!("threads/{}-{number}.md", repo.as_str().replace('/', "-"))
            }
        }
    }

    /// `status.md`: its step, route, repos, pin, steps, members, triage answers, verdicts by subject with each PR's
    /// turn as `carry` decides which verdicts count. A turn the carry cannot tell reads as not known.
    pub fn status<C: Carries + ?Sized>(
        &self,
        routing: &Routing,
        carry: &mut C,
    ) -> String {
        let mut page = Page {
            task: self,
            lines: Vec::new(),
        };
        page.state();
        page.steps();
        page.members();
        page.triage(routing);
        page.verdicts(carry);
        page.lines.join("\n") + "\n"
    }

    /// A help in its PR's thread: when, who, how long and what; the file's title first in a new file.
    pub(crate) fn help_entry(
        at: At,
        (change, help): (&ChangeName, &PrHelped),
        new: bool,
    ) -> String {
        let start = Task::thread_title(change, new);
        format!("{start}\n## {at} · helped by {}\n", help.help)
    }

    /// The first line of the thread of `pr`, where its file is `new`.
    fn thread_title(pr: &impl fmt::Display, new: bool) -> String {
        match new {
            true => format!("# {pr}\n"),
            false => String::new(),
        }
    }

    /// One entry of a PR's thread: its header, then `text` as written; the file's title first in a new file.
    pub(crate) fn thread_entry(
        &self,
        entry: &super::Entry<'_>,
        text: &str,
        new: bool,
    ) -> String {
        let start = Task::thread_title(entry.subject().of(self).first().as_ref(), new);
        let header = self.heading(entry);
        // White space, and the four separators U+001C to U+001F, which Unicode does not count as white space.
        match text.trim_matches(|c: char| {
            c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
        }) {
            "" => format!("{start}\n{header}\n"),
            text => format!("{start}\n{header}\n\n{text}\n"),
        }
    }
}

/// `status.md` as it is written: the task it shows and its lines so far.
struct Page<'t> {
    task: &'t Task,
    lines: Vec<String>,
}

impl Page<'_> {
    fn text(&mut self, lines: &[&str]) {
        self.lines
            .extend(lines.iter().map(|line| (*line).to_owned()));
    }

    fn state(&mut self) {
        let task = self.task;
        let route = match &task.route {
            None => "not yet".to_owned(),
            Some(route) if route.agree.is_empty() => route.name.to_string(),
            Some(route) => {
                format!("{}, agreement from {}", route.name, route.agree.join(", "))
            }
        };
        let pin = match &task.pin {
            Some(pin) => format!("company `{pin}`"),
            None => "none".to_owned(),
        };
        self.lines.extend([
            format!("# {} {}", task.id, task.title),
            String::new(),
            format!("- **Step**: {}", task.step()),
            format!("- **Route**: {route}"),
            format!("- **Repos**: {}", task.repos.join(", ")),
            format!("- **Pin**: {pin}"),
        ]);
        if task.standing {
            self.text(&[
                "- **Standing**: yes, closed only by the manager's `co step <id> done --note \"finished: …\"`",
            ]);
        }
    }

    fn steps(&mut self) {
        self.text(&[
            "",
            "## Steps",
            "",
            "| at | step | by | note |",
            "|---|---|---|---|",
        ]);
        for step in &self.task.steps {
            let (at, by, note) = (&step.at, &step.session, Cell(&step.note));
            self.lines
                .push(format!("| {at} | {} | {by} | {note} |", step.step));
        }
    }

    fn members(&mut self) {
        let task = self.task;
        self.text(&[
            "",
            "## Members",
            "",
            "| role | session | name | repo |",
            "|---|---|---|---|",
        ]);
        for (member, role) in &task.members {
            let name = Cell(task.names.get(member).map_or("", String::as_str));
            let repos = task
                .scopes
                .get(member)
                .map(|repos| repos.join(", "))
                .unwrap_or_default();
            self.lines
                .push(format!("| {role} | {member} | {name} | {repos} |"));
        }
    }

    fn triage(&mut self, routing: &Routing) {
        let Some(route) = &self.task.route else {
            return
        };
        self.text(&["", "## Triage", "", "| question | answer |", "|---|---|"]);
        let asks: BTreeMap<&str, &str> = routing
            .questions
            .iter()
            .map(|q| (q.key.as_str(), q.ask.as_str()))
            .collect();
        for (key, yes) in &route.answers {
            let ask = asks.get(key.as_str()).copied().unwrap_or(key);
            self.lines
                .push(format!("| {ask} | {} |", if *yes { "yes" } else { "no" }));
        }
    }

    fn verdicts<C: Carries + ?Sized>(&mut self, carry: &mut C) {
        let task = self.task;
        let judged = task
            .verdicts()
            .map(|v| v.body.subject.of(task).first().into_owned());
        let subjects: IndexSet<Subject> =
            task.prs.keys().map(Subject::from).chain(judged).collect();
        if subjects.is_empty() {
            return;
        }
        self.text(&[
            "",
            "## Verdicts",
            "",
            "Reviews, self-reviews, route agreements and release verdicts; a PR's discussion is its thread.",
        ]);
        // The file changes with an event alone, so the time is that of the newest one.
        let newest = task.events.last().map(|event| event.at);
        // The file is as its newest event left it, and so is what each change needs.
        let mut turns = task.turns(carry).by(&ByThread);
        for subject in subjects {
            let change = subject.change();
            let author = match change.as_ref().and_then(|change| task.prs.get(change)) {
                Some(author) => {
                    format!(" (author {})", task.names.get(author).unwrap_or(author))
                }
                None => String::new(),
            };
            self.lines.extend([
                String::new(),
                format!("### {subject}{author}"),
                String::new(),
            ]);
            let shown = change.filter(|_| task.request_of(&subject).is_some());
            if let Some(change) = &shown {
                let waiting = turns.turn(change).map_or_else(
                    |error| {
                        tracing::warn!(%error, "co_store::task::Page::verdicts: whom the PR waits on is not known");
                        Some("not known, as GitHub did not tell which earlier verdicts count".to_owned())
                    },
                    |turn| match task.settled.get(change) {
                        Some(settled) => {
                            Some(format!("nobody: {} since {}", settled.body.state, settled.at))
                        }
                        None => turn.map(|turn| {
                            let mover = turn.mover(newest.unwrap_or(turn.since));
                            format!("{}, since {}", Mover::told(mover.as_ref()), turn.since)
                        }),
                    },
                );
                if let Some(waiting) = waiting {
                    let path = Task::thread_path(change);
                    self.lines.extend([
                        format!("- **Thread**: [{path}]({path})"),
                        format!("- **Waiting on**: {waiting}"),
                        String::new(),
                    ]);
                }
            }
            self.text(&[
                "| at | commit | role | verdict | checks | note |",
                "|---|---|---|---|---|---|",
            ]);
            for recorded in task
                .verdicts()
                .filter(|v| *v.body.subject.of(task).first() == subject)
            {
                let verdict = recorded.body;
                let sha = verdict.sha.as_ref().map_or("", ShortSha::short_sha);
                self.lines.push(format!(
                    "| {} | {sha} | {} | {}{}{} | {} | {} |",
                    recorded.at,
                    verdict.role,
                    verdict.decision,
                    verdict.place(),
                    verdict.basis(),
                    Cell(&verdict.checks.join(", ")),
                    Cell(&verdict.note)
                ));
            }
        }
    }
}

/// A text as a table's cell shows it: on one line, its bars escaped.
struct Cell<'t>(&'t str);

impl fmt::Display for Cell<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0.cell())
    }
}
