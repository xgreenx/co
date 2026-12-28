//! The prompt that sends a session to its unread company messages.

use std::{
    fmt,
    sync::LazyLock,
};

use co_core::pattern;
use jiff::SignedDuration;
use regex::Regex;

/// How long a wake's claude may run before it is stopped.
pub const WAKE_LIMIT: SignedDuration = SignedDuration::from_hours(4);

/// A company message's id, such as `M-1`.
static MESSAGE: LazyLock<Regex> = pattern!(r"M-\d+");

/// The prompt that sends a session to its unread messages, by id: the watcher's wake. `co` is the path of the
/// `co` command it names.
pub struct Summon<'a> {
    /// The unread messages' ids.
    pub ids: Vec<&'a str>,
    /// The `co` command the prompt names.
    pub co: &'a str,
}

impl Summon<'_> {
    /// Whether a text is a summons, whole: its ids are all that varies. A summons with the meeting clause co wrote
    /// while it served meetings counts too, as transcripts still hold it.
    pub fn is(text: &str, co: &str) -> bool {
        let ids = MESSAGE.find_iter(text).map(|id| id.as_str()).collect();
        let summon = Summon { ids, co };
        let meeting = format!(
            "; a meeting's message in its meeting, `{co} meet say <G-…> --body-file -`"
        );
        summon.text("") == text || summon.text(&meeting) == text
    }

    /// The summons, `meeting` between its answer and its notice.
    fn text(&self, meeting: &str) -> String {
        let Self { ids, co } = self;
        format!(
            "{} unread company messages ({}). Run `{co} msg inbox`, act on them, and answer with `{co} msg send \
             <sender> --body-file -`{meeting}; a notice needs no answer.",
            ids.len(),
            ids.join(", "),
        )
    }
}

impl fmt::Display for Summon<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text(""))
    }
}
