//! `status.md`: a task's state for a reader on GitHub.

use std::collections::BTreeMap;
use std::fmt;

use co_core::{PullRequestRef, Routing};
use indexmap::IndexSet;

use super::{Carries, Task};

impl Task {
    /// A PR's review thread inside its task folder: `threads/<owner>-<repo>-<n>.md`; none for a subject that is no
    /// PR link.
    pub fn thread_path(url: &str) -> Option<String> {
        let pr: PullRequestRef = url.parse().ok()?;
        Some(format!(
            "threads/{}-{}.md",
            pr.repo.as_str().replace('/', "-"),
            pr.number
        ))
    }

    /// `status.md`: its step, route, repos, pin, steps, members, triage answers, verdicts by subject with each PR's
    /// turn as `carry` decides which verdicts count, and blockers. A turn the carry cannot tell reads as not known.
    pub fn status<C: Carries + ?Sized>(&self, routing: &Routing, carry: &mut C) -> String {
        let mut page = Page {
            task: self,
            lines: Vec::new(),
        };
        page.state();
        page.steps();
        page.members();
        page.triage(routing);
        page.verdicts(carry);
        page.blockers();
        page.lines.join("\n") + "\n"
    }

    /// One entry of a PR's thread: its header, then `text` as written; the file's title first in a new file.
    pub(crate) fn thread_entry(&self, entry: &super::Entry<'_>, text: &str, new: bool) -> String {
        let start = if new {
            format!("# {}\n", entry.subject())
        } else {
            String::new()
        };
        let header = self.heading(entry);
        // White space, and the four separators U+001C to U+001F, which Unicode does not count as white space.
        match text.trim_matches(|c: char| c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)) {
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
        self.lines.extend(lines.iter().map(|line| (*line).to_owned()));
    }

    fn state(&mut self) {
        let task = self.task;
        let route = match &task.route {
            None => "not yet".to_owned(),
            Some(route) if route.agree.is_empty() => route.name.to_string(),
            Some(route) => format!("{}, agreement from {}", route.name, route.agree.join(", ")),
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
        self.text(&["", "## Steps", "", "| at | step | by | note |", "|---|---|---|---|"]);
        for step in &self.task.steps {
            let (at, by, note) = (&step.at, &step.session, Cell(&step.note));
            self.lines.push(format!("| {at} | {} | {by} | {note} |", step.step));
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
            self.lines.push(format!("| {role} | {member} | {name} | {repos} |"));
        }
    }

    fn triage(&mut self, routing: &Routing) {
        let Some(route) = &self.task.route else { return };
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
        let judged = task.verdicts.iter().map(|v| &v.body.subject);
        let subjects: IndexSet<&String> = task.prs.keys().chain(judged).collect();
        if subjects.is_empty() {
            return;
        }
        self.text(&[
            "",
            "## Verdicts",
            "",
            "Reviews, self-reviews, route agreements and release verdicts; a PR's discussion is its thread.",
        ]);
        let mut turns = task.turns(carry);
        for subject in subjects {
            let author = match task.prs.get(subject) {
                Some(author) => format!(" (author {})", task.names.get(author).unwrap_or(author)),
                None => String::new(),
            };
            self.lines
                .extend([String::new(), format!("### {subject}{author}"), String::new()]);
            let waiting = turns.turn(subject).map_or_else(
                |error| {
                    tracing::warn!(%error, "co_store::task::Page::verdicts: whom the PR waits on is not known");
                    Some("not known, as GitHub did not tell which earlier verdicts count".to_owned())
                },
                |turn| turn.map(|turn| format!("{} since {}", turn.who, turn.since)),
            );
            if let (Some(waiting), Some(path)) = (waiting, Task::thread_path(subject)) {
                self.lines.extend([
                    format!("- **Thread**: [{path}]({path})"),
                    format!("- **Waiting on**: {waiting}"),
                    String::new(),
                ]);
            }
            self.text(&[
                "| at | commit | role | verdict | checks | note |",
                "|---|---|---|---|---|---|",
            ]);
            for recorded in task.verdicts.iter().filter(|v| v.body.subject == *subject) {
                let verdict = &recorded.body;
                let sha: String = verdict.sha.as_deref().unwrap_or_default().chars().take(12).collect();
                self.lines.push(format!(
                    "| {} | {sha} | {} | {} | {} | {} |",
                    recorded.at,
                    verdict.role,
                    verdict.decision,
                    Cell(&verdict.checks.join(", ")),
                    Cell(&verdict.note)
                ));
            }
        }
    }

    fn blockers(&mut self) {
        let task = self.task;
        if task.blockers.is_empty() {
            return;
        }
        self.text(&[
            "",
            "## Blockers",
            "",
            "| id | from | to | what | options | recommend | resolved |",
            "|---|---|---|---|---|---|---|",
        ]);
        for (id, recorded) in &task.blockers {
            let blocker = &recorded.body;
            let resolved = task
                .resolutions
                .get(id)
                .map_or("open", |done| done.body.decision.as_str());
            self.lines.push(format!(
                "| {id} | {} | {} | {} | {} | {} | {} |",
                blocker.role,
                blocker.to,
                Cell(&blocker.what),
                Cell(&blocker.options.join("; ")),
                Cell(&blocker.recommend),
                Cell(resolved)
            ));
        }
    }
}

/// A text as a table's cell shows it: on one line, its bars escaped.
struct Cell<'t>(&'t str);

impl fmt::Display for Cell<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0.replace('|', "\\|").replace('\n', " "))
    }
}
