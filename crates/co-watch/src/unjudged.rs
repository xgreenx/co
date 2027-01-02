//! The unjudged notes duty: the notes that wait for a reader's word go to one team lead a day, who has them read.

use std::{
    collections::BTreeSet,
    sync::Arc,
    time::Duration,
};

use co_core::{
    CompanyRoles,
    NoteId,
    Presence,
    Refusal,
    StaffRow,
    TEAM_LEAD,
};
use co_ledger::notes::{
    Notes,
    Source,
};
use co_messages::{
    messages::record::Wake,
    msg::notices::WatcherSends,
};
use co_store::store::ReadStore;
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    attendance::Attendance,
    day::DAY,
    duty::{
        Duty,
        PassError,
        Tell,
    },
};

/// How often a pass looks whether the notes it handed out are read.
const EVERY: Duration = Duration::from_secs(60 * 60);

/// The unjudged notes duty.
pub struct Unjudged<A> {
    /// The notes and the owner's stop.
    pub store: Arc<ReadStore>,
    /// Takes an ask back once its notes are read.
    pub sends: WatcherSends,
    /// What each standing member does.
    pub attendance: A,
}

/// The notes a member was handed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Handed {
    /// The member's name.
    pub reader: String,
    /// When.
    pub at: Timestamp,
    /// The notes.
    pub notes: BTreeSet<NoteId>,
    /// What the ask says, while it stands.
    pub text: Option<String>,
}

impl Handed {
    /// `notes` for `reader`, handed over at `now`.
    fn over(reader: &StaffRow, notes: BTreeSet<NoteId>, now: Timestamp) -> Handed {
        let commands: Vec<String> = notes
            .iter()
            .map(|id| format!("- `bin/co memory read {id}`"))
            .collect();
        let text = format!(
            "{} waits for a reader's word, and none of it is yours. Please run each, one after the other: the reader \
             judges it against today's code, and the note goes live or out.\n{}\nWhat is still unread tomorrow goes to \
             somebody else.",
            match notes.len() {
                1 => "1 note".to_owned(),
                many => format!("Each of {many} notes"),
            },
            commands.join("\n")
        );
        Handed {
            reader: reader.name.clone(),
            at: now,
            notes,
            text: Some(text),
        }
    }
}

impl<A: Attendance> Unjudged<A> {
    /// The member that `waiting`, each note with its writer, go to: a team lead, first the one who wrote the fewest of
    /// them, then one at rest, then the next by name after `last`.
    fn reader(
        &self,
        waiting: &[(NoteId, String)],
        last: Option<&str>,
    ) -> Result<Option<StaffRow>, Refusal> {
        let mut staff = self.attendance.rows()?;
        staff.retain(|member| {
            CompanyRoles::position_of(&member.role) == TEAM_LEAD
                && member.state != Presence::Off
        });
        let first = staff.into_iter().min_by_key(|member| {
            let own = waiting.iter().filter(|(_, by)| *by == member.name).count();
            let before = last.is_some_and(|last| member.name.as_str() <= last);
            (
                own,
                member.state != Presence::Idle,
                before,
                member.name.clone(),
            )
        });
        Ok(first)
    }
}

impl<A: Attendance> Duty for Unjudged<A> {
    const NAME: &'static str = "unjudged-notes";
    const EVERY: Duration = EVERY;
    /// Its words go to leads and managers alone.
    const WAITS: bool = false;
    type Told = Option<Handed>;
    type Error = PassError;

    /// A start of the daemon brings no second ask: the day runs from the last one. Under a stop that leaves some rows out
    /// nobody is asked either.
    fn pass(
        &mut self,
        told: &mut Option<Handed>,
        now: Timestamp,
    ) -> Result<Vec<Tell>, PassError> {
        let notes = Notes::of(&*self.store)?;
        let waiting: Vec<(NoteId, String)> = notes
            .waiting()
            // The daemon shows a message to who sent or got it, so its writer alone can have such a note read.
            .filter(|standing| {
                !matches!(standing.note.form.source, Source::Message { .. })
            })
            .map(|standing| (standing.note.id, standing.note.by.clone()))
            .collect();
        let day_over = told
            .as_ref()
            .is_none_or(|handed| now.duration_since(handed.at).unsigned_abs() >= DAY);
        if let Some(handed) = told {
            let read = !waiting.iter().any(|(id, _)| handed.notes.contains(id));
            if let Some(text) = handed.text.take_if(|_| read || day_over) {
                self.sends.take_back(&text)?;
            }
        }
        if !day_over || waiting.is_empty() || self.store.roster()?.hold.is_some() {
            return Ok(Vec::new());
        }
        let last = told.as_ref().map(|handed| handed.reader.as_str());
        let Some(reader) = self.reader(&waiting, last)? else {
            return Ok(Vec::new());
        };
        let others = waiting.into_iter().filter(|(_, by)| *by != reader.name);
        let notes: BTreeSet<NoteId> = others.map(|(id, _)| id).collect();
        if notes.is_empty() {
            return Ok(Vec::new());
        }
        let handed = Handed::over(&reader, notes, now);
        let tells = handed
            .text
            .iter()
            .map(|text| Tell::owed(&reader.session, text, Wake::Now));
        let tells = tells.collect();
        *told = Some(handed);
        Ok(tells)
    }
}
