//! What a text names: task ids and pull requests, and the company commands a transcript's tool calls run.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use regex::Regex;

static TASK_ID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bT-\d{4,}\b").expect("TASK_ID is a valid pattern"));
/// A PR's link: its `owner/repo` and number.
pub(crate) static PR_URL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"github\.com/([\w.-]+/[\w.-]+)/pull/(\d+)").expect("PR_URL is a valid pattern"));
static PR_NUMBER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\bPR[ #]+(\d+)\b").expect("PR_NUMBER is a valid pattern"));
/// The reminders the harness adds to a prompt: they name what the harness saw, not what the prompt asks.
pub(crate) static REMINDER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)<system-reminder>.*?</system-reminder>").expect("REMINDER is a valid pattern"));
/// A request a standing member takes: the messages `co msg inbox` prints, each under its header line. `co` is matched
/// by its subcommands: a session may run it from a branch's build. `msg inbox --all` prints the history, read messages
/// too, and asks for nothing.
static INBOX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bmsg\s+inbox\b").expect("INBOX is a valid pattern"));
pub(crate) static MESSAGE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^M-\d+ from ").expect("MESSAGE is a valid pattern"));
/// A message as co's hooks and prompts carry it to a session: its header line, then its text with every line quoted. A
/// header line quoted in another's text is none, and one too long to carry has no text under it.
static CARRIED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^(M-\d+) from .*((?:\n> .*)+)").expect("CARRIED is a valid pattern"));
/// The task of a verdict or thread entry a member writes.
pub(crate) static VERDICT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b(?:verdict|thread)\s+(T-\d{4,})\b").expect("VERDICT is a valid pattern"));
/// What ties a transcript to the app id `co`'s log names: the messages its own `co msg send` reports and its `co msg
/// read` marks. A send's other output, a message quoted in a body, names nothing.
pub(crate) static SEND: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\bmsg\s+send\b").expect("SEND is a valid pattern"));
pub(crate) static SENT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^sent (M-\d+) to ").expect("SENT is a valid pattern"));
pub(crate) static READ: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\bmsg\s+read((?:\s+M-\d+)+)").expect("READ is a valid pattern"));
pub(crate) static MESSAGE_ID: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"M-\d+").expect("MESSAGE_ID is a valid pattern"));
/// A turn the session did not start on a person's or a session's word: an agent or a command finished, CI moved, a
/// linked session reported.
pub(crate) static NOTICE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"<(?:task-notification|side-sessions-event|ci-monitor-event)\b").expect("NOTICE is a valid pattern")
});
/// Records a person's slash command leaves: they continue the turn before them.
pub(crate) static COMMAND: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*<(?:local-command-caveat|command-name|local-command-stdout|local-command-stderr)\b")
        .expect("COMMAND is a valid pattern")
});
/// A subagent launched to review.
pub(crate) static REVIEW: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\breview|\bre-?check|\baudit|\bverdict").expect("REVIEW is a valid pattern"));

/// Task ids, PR links as `owner/repo#n` and bare PR numbers as `#n`, sorted.
pub fn refs(text: &str) -> Vec<String> {
    let mut found: BTreeSet<String> = TASK_ID.find_iter(text).map(|m| m.as_str().to_owned()).collect();
    found.extend(PR_URL.captures_iter(text).map(|c| format!("{}#{}", &c[1], &c[2])));
    found.extend(PR_NUMBER.captures_iter(text).map(|c| format!("#{}", &c[1])));
    found.into_iter().collect()
}

/// Whether `command` reads the inbox's unread messages: a `msg inbox` with no `--all` on the rest of its line.
pub(crate) fn reads_inbox(command: &str) -> bool {
    INBOX.find_iter(command).any(|m| {
        let rest = &command[m.end()..];
        let line = rest.split('\n').next().unwrap_or(rest);
        !line.contains("--all")
    })
}

/// A message a text carries whole.
pub(crate) struct Carried<'t> {
    /// Its id.
    pub(crate) id: &'t str,
    /// Its text, each line quoted.
    pub(crate) text: &'t str,
}

impl<'t> Carried<'t> {
    /// Each message `text` carries, in order.
    pub(crate) fn all(text: &'t str) -> impl Iterator<Item = Carried<'t>> {
        CARRIED.captures_iter(text).map(|found| {
            let (_, [id, text]) = found.extract();
            Carried { id, text }
        })
    }
}

/// Refs kept sorted, each once.
pub(crate) trait Sorted {
    /// Adds `found`, keeping them sorted and each once.
    fn merge(&mut self, found: impl IntoIterator<Item = String>);
}

impl Sorted for Vec<String> {
    fn merge(&mut self, found: impl IntoIterator<Item = String>) {
        let mut all: BTreeSet<String> = self.drain(..).collect();
        all.extend(found);
        self.extend(all);
    }
}

/// The first `chars` characters of `text`.
pub(crate) fn head(text: &str, chars: usize) -> &str {
    text.char_indices().nth(chars).map_or(text, |(at, _)| &text[..at])
}
