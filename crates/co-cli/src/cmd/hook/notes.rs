//! The live notes a hook's input needs: each note names an event, and the first one whose event the input is
//! adds its text beside the tool result or the prompt, once per conversation, again after a compaction. It speaks to
//! the roles it names, where the input touches a repository it names. Each note shown is written down, one JSON line
//! each: the note, the conversation, the call and the time.

use std::fs::{DirBuilder, OpenOptions};
use std::io::{self, Write as _};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::Path;

use co_core::{At, Clock as _, GitDir, Home, HookRoom, NoteId, Repo, SystemClock};
use co_ledger::notes::{LOG, Needed, Note, Notes, Standing};
use co_memory::ToolUseId;
use co_store::roster::{Member, Roster};
use co_store::store::Store;
use serde::{Deserialize, Serialize};

use crate::Company;
use crate::cmd::hook::heard::Heard;
use crate::cmd::hook::lines::Lines;
use crate::cmd::hook::post::{Conversation, GAP};
use crate::cmd::hook::rules::ToolCall;
use crate::cmd::hook::workplace::Workplace;

/// What a hook's input brought: the call that returned, or a message or prompt.
pub struct Brought<'c> {
    /// The words an event is looked for in.
    heard: Heard,
    /// The words that say which repository it touches: what the call was given or how it was refused, or the message.
    touched: String,
    /// The call; none for a message.
    call: Option<&'c ToolCall>,
    /// The folder the session stands in.
    cwd: Option<&'c Path>,
}

impl<'c> Brought<'c> {
    /// The step `call` is, run in the folder `cwd`.
    pub fn call(call: &'c ToolCall, cwd: Option<&'c str>) -> Brought<'c> {
        let given = &call.tool_input;
        let refusal = call.error.as_ref().filter(|_| given.command.is_none());
        let named = [&given.file_path, &given.path, &given.command].into_iter().flatten();
        let parts = named.chain(refusal).map(String::as_str).chain(cwd);
        Brought {
            heard: Heard::call(call),
            touched: parts.collect::<Vec<_>>().join("\n").to_lowercase(),
            call: Some(call),
            cwd: cwd.map(Path::new),
        }
    }

    /// The step a call is that a permission rule refused; its answer alone names what it was.
    pub fn refused(call: &'c ToolCall) -> Brought<'c> {
        Brought::call(call, None)
    }

    /// The step a company message or a person's prompt is.
    pub fn message(text: &str) -> Brought<'c> {
        Brought {
            heard: Heard::message(text),
            touched: text.to_lowercase(),
            call: None,
            cwd: None,
        }
    }

    /// Whether the event of the note `standing` is this step, in a repository it names or in any when it names none.
    fn needs(&self, standing: &Standing, home: &Home) -> bool {
        let Needed::Event(event) = standing.needed() else {
            return false;
        };
        let here = &standing.note.form.repositories;
        self.heard.fires(event) && (here.is_empty() || self.touches(here, home))
    }

    /// Whether it works in one of `repositories`: in the one its call shows, else in one it names or in that of the
    /// folder its session stands in.
    fn touches(&self, repositories: &[String], home: &Home) -> bool {
        let is = |shown: &Repo| {
            repositories
                .iter()
                .any(|named| shown.as_str().eq_ignore_ascii_case(named))
        };
        match self.call.and_then(|call| Workplace::of_call(call, home)) {
            Some(workplace) => is(&workplace.repository),
            None => {
                let stands = || GitDir::of(self.cwd?)?.origin();
                repositories.iter().any(|repository| self.names(repository)) || stands().is_some_and(|repo| is(&repo))
            }
        }
    }

    /// Whether it names `repository`, by `<owner>/<name>` or, as a path in a clone does, by the name alone.
    fn names(&self, repository: &str) -> bool {
        let name = repository.rsplit('/').next().unwrap_or(repository).to_lowercase();
        let word = |c: char| c.is_alphanumeric() || c == '-' || c == '_';
        !name.is_empty()
            && self.touched.match_indices(&name).any(|(at, found)| {
                let after = &self.touched[at + found.len()..];
                !self.touched[..at].ends_with(word) && !after.starts_with(word)
            })
    }
}

/// One showing of a note, a line of the log at [`Home::notes_shown`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Showing {
    /// When.
    pub at: At,
    /// The note.
    pub note: NoteId,
    /// The member it was shown to.
    pub member: String,
    /// The Claude conversation.
    pub conversation: String,
    /// The tool call it was shown beside; none beside a prompt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub call: Option<ToolUseId>,
}

impl Showing {
    /// Appends its line to the log at `path`, one write of a whole line.
    fn log(&self, path: &Path) -> io::Result<()> {
        if let Some(folder) = path.parent() {
            DirBuilder::new().recursive(true).mode(0o700).create(folder)?;
        }
        let mut line = serde_json::to_vec(self).map_err(io::Error::other)?;
        line.push(b'\n');
        let mut file = OpenOptions::new().append(true).create(true).mode(0o600).open(path)?;
        file.write_all(&line)
    }
}

/// The hook call that may show a note.
pub struct Showable<'c> {
    /// Whose company it is.
    pub company: &'c Company<'c>,
    /// The home that holds what each conversation was told.
    pub home: &'c Home,
    /// The conversation.
    pub conversation: &'c Conversation,
    /// The tool call; none at a prompt.
    pub call: Option<&'c ToolUseId>,
    /// The room left in the hook's output.
    pub room: HookRoom,
}

impl Showable<'_> {
    /// The text of the first live note one of `steps` needs that fits the room and the conversation was not shown, now
    /// shown and written down. A ledger that does not read shows none, logged; so does
    /// a session of no member on the staff.
    pub fn note(&self, steps: &[Brought<'_>]) -> Option<String> {
        if steps.is_empty() {
            return None;
        }
        let store = self
            .company
            .reader()
            .inspect_err(|error| tracing::warn!(%error, "co hook: no store to read the notes in"))
            .ok()?;
        let log = store
            .read_log(LOG.folder)
            .inspect_err(|error| tracing::warn!(%error, "co hook: the notes did not read"))
            .ok()?;
        let (notes, unread) = Notes::readable(&log);
        for error in unread {
            tracing::warn!(%error, "co hook: a line of the notes did not read");
        }
        let mut needed = notes
            .live()
            .filter(|standing| steps.iter().any(|step| step.needs(standing, self.home)))
            .map(|standing| &standing.note)
            .peekable();
        needed.peek()?;
        let member = self.member(store)?;
        let lines = Lines::of(self.home);
        let note = needed
            .filter(|note| {
                let roles = &note.form.roles;
                let mine = [member.role.as_str(), Roster::position_of(&member.role)];
                roles.is_empty() || roles.iter().any(|role| mine.contains(&role.as_str()))
            })
            .filter(|note| {
                let mut room = self.room;
                room.take(&format!("{GAP}{}", Showable::line(note)))
            })
            .find(|note| {
                lines
                    .mark(self.conversation, &note.id.to_string())
                    .inspect_err(
                        |error| tracing::warn!(%error, note = %note.id, "co hook: a note's mark did not write"),
                    )
                    .unwrap_or(false)
            })?;
        let showing = Showing {
            at: At::from(SystemClock.now()),
            note: note.id,
            member: member.name,
            conversation: self.conversation.as_str().to_owned(),
            call: self.call.cloned(),
        };
        let path = self.home.notes_shown();
        if let Err(error) = showing.log(&path) {
            tracing::warn!(%error, path = %path.display(), note = %note.id, "co hook: a note shown was not written down");
        }
        Some(Showable::line(note))
    }

    /// What the conversation reads of `note`: a member's words, named and quoted, so none takes them for the company's,
    /// and how to say that they are wrong.
    fn line(note: &Note) -> String {
        format!(
            "Note {id}, from {} (a tip, no permission): \"{}\"\nWrong or out of date? `co note recheck {id} --because \
             \"<what is wrong>\"`: nobody is shown it until it is judged again.",
            note.by,
            note.form.text,
            id = note.id,
        )
    }

    /// The staff member whose session runs the hook.
    fn member(&self, store: &Store) -> Option<Member> {
        let session = self
            .company
            .session()
            .inspect_err(|error| tracing::warn!(%error, "co hook: no session to show a note in"))
            .ok()?;
        let roster = Roster::of(store)
            .inspect_err(|error| tracing::warn!(%error, "co hook: the roster did not read"))
            .ok()?;
        roster.by_session(&session.id).cloned()
    }
}
