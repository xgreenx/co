//! What a text names: task ids and pull requests, and the company commands a transcript's tool calls run.

use std::{
    collections::{
        BTreeSet,
        HashSet,
    },
    sync::{
        Arc,
        LazyLock,
    },
};

use co_core::{
    TaskId,
    pattern,
};
use regex::Regex;

/// A PR's link: its `owner/repo` and number.
static PR_URL: LazyLock<Regex> = pattern!(r"github\.com/([\w.-]+/[\w.-]+)/pull/(\d+)");
static PR_NUMBER: LazyLock<Regex> = pattern!(r"\bPR[ #]+(\d+)\b");
/// The reminders the harness adds to a prompt: they name what the harness saw, not what the prompt asks.
pub(crate) static REMINDER: LazyLock<Regex> =
    pattern!(r"(?s)<system-reminder>.*?</system-reminder>");
/// A request a standing member takes: the messages `co msg inbox` prints, each under its header line. `co` is matched
/// by its subcommands: a session may run it from a branch's build. `msg inbox --all` prints the history, read messages
/// too, and asks for nothing. The match goes to the command's own end.
static INBOX: LazyLock<Regex> = pattern!(r"\bmsg\s+inbox\b(?:>&|&>|[^\n;|&])*");
pub(crate) static MESSAGE: LazyLock<Regex> = pattern!(r"(?m)^M-\d+ from ");
/// A message as co's hooks and prompts carry it to a session: its header line, then its text with every line quoted. A
/// header line quoted in another's text is none, and one too long to carry has no text under it.
static CARRIED: LazyLock<Regex> = pattern!(r"(?m)^(M-\d+) from .*((?:\n> .*)+)");
/// The task of a verdict or thread entry a member writes.
pub(crate) static VERDICT: LazyLock<Regex> =
    pattern!(r"\b(?:verdict|thread)\s+(T-\d{4,})\b");
/// What ties a transcript to the app id `co`'s log names: the messages its own `co msg send` reports and its `co msg
/// read` marks. A send's other output, a message quoted in a body, names nothing.
pub(crate) static SEND: LazyLock<Regex> = pattern!(r"\bmsg\s+send\b");
pub(crate) static SENT: LazyLock<Regex> = pattern!(r"(?m)^sent (M-\d+) to ");
pub(crate) static READ: LazyLock<Regex> = pattern!(r"\bmsg\s+read((?:\s+M-\d+)+)");
pub(crate) static MESSAGE_ID: LazyLock<Regex> = pattern!(r"M-\d+");
/// A turn the session did not start on a person's or a session's word: an agent or a command finished, CI moved, a
/// linked session reported.
pub(crate) static NOTICE: LazyLock<Regex> =
    pattern!(r"<(?:task-notification|side-sessions-event|ci-monitor-event)\b");
/// Records a person's slash command leaves: they continue the turn before them.
pub(crate) static COMMAND: LazyLock<Regex> = pattern!(
    r"^\s*<(?:local-command-caveat|command-name|local-command-stdout|local-command-stderr)\b"
);
/// A subagent launched to review.
pub(crate) static REVIEW: LazyLock<Regex> =
    pattern!(r"(?i)\breview|\bre-?check|\baudit|\bverdict");

/// Task ids, PR links as `owner/repo#n` and bare PR numbers as `#n`, sorted.
pub fn refs(text: &str) -> Vec<String> {
    let mut found: BTreeSet<String> =
        TaskId::named_in(text).map(|id| id.to_string()).collect();
    found.extend(
        PR_URL
            .captures_iter(text)
            .map(|c| format!("{}#{}", &c[1], &c[2])),
    );
    found.extend(PR_NUMBER.captures_iter(text).map(|c| format!("#{}", &c[1])));
    found.into_iter().collect()
}

/// Whether `command` reads the inbox's unread messages: a `msg inbox` with no `--all` of its own.
pub(crate) fn reads_inbox(command: &str) -> bool {
    INBOX.find_iter(command).any(|inbox| {
        !inbox
            .as_str()
            .split_whitespace()
            .any(|word| word == "--all")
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

impl<T: From<String> + Ord> Sorted for Vec<T> {
    fn merge(&mut self, found: impl IntoIterator<Item = String>) {
        let mut all: BTreeSet<T> = self.drain(..).collect();
        all.extend(found.into_iter().map(T::from));
        self.extend(all);
    }
}

/// The refs that turns name, each text held once: most turns name the refs that others name too.
#[derive(Debug, Default)]
pub struct Words(HashSet<Arc<str>>);

impl Words {
    /// Puts the held text in place of each of `refs` that equals one, and holds the others.
    pub(crate) fn share(&mut self, refs: &mut [Arc<str>]) {
        for text in refs {
            if let Some(held) = self.0.get(text) {
                *text = Arc::clone(held);
            } else {
                self.0.insert(Arc::clone(text));
            }
        }
    }
}

/// The first `chars` characters of `text`.
pub(crate) fn head(text: &str, chars: usize) -> &str {
    text.char_indices()
        .nth(chars)
        .map_or(text, |(at, _)| &text[..at])
}
