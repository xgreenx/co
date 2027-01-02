//! What the reader is shown beside a note: the text around each place it names, and where its event came lately.

use std::io;

use co_core::{
    NoteId,
    Refusal,
    daemon::{
        Daemon,
        ask,
    },
};
use co_ledger::{
    decisions::Ledger,
    notes::{
        Notes,
        Place,
        Shown,
        Source,
        Standing,
        Without,
    },
};
use co_messages::envelope::ShowRoute;
use co_reader::{
    Opened,
    Screen,
};
use co_store::store::ReadStore;

use super::{
    have::Have,
    kept::KeptTexts,
    witness::Steps,
};
use crate::{
    Company,
    cmd::{
        hook::heard::{
            Firings,
            Transcripts,
        },
        memory::reader::Evidence,
        msg::ANSWER,
    },
};

/// Stands for a text that is gone.
const GONE: &str = "its session's transcript or message is gone";

/// Where the places of a note stand.
struct Opening<'p> {
    /// The members' transcripts.
    transcripts: &'p Transcripts,
    /// The company's messages.
    daemon: &'p dyn Daemon,
    /// What of them the reader is not shown.
    screen: Screen<'p>,
}

impl Evidence {
    /// What the reader is shown beside note `id` of `store`.
    pub(crate) fn of(
        company: &Company<'_>,
        store: &ReadStore,
        id: NoteId,
    ) -> Result<Evidence, Refusal> {
        let notes = Notes::of(store)?;
        let transcripts = Transcripts::of(company, store)?;
        let closed = company.build().closed_tasks()?;
        let opening = Opening {
            transcripts: &transcripts,
            daemon: company.daemon()?,
            screen: Screen {
                approvals: &company.config()?.approvals,
                closed: &closed,
            },
        };
        let standing = notes.note(id)?;
        let ledger = Ledger::of(store)?;
        let kept = KeptTexts {
            closed: &closed,
            decisions: &ledger,
            daemon: opening.daemon,
        };
        if kept.any(standing.note.task.as_deref())
            || kept.holds(&standing.note.form, standing.event())?
        {
            return Ok(Evidence {
                kept: true,
                ..Evidence::default()
            });
        }
        let have = Have {
            company,
            store,
            notes: &notes,
            closed: &closed,
        };
        Ok(Evidence {
            have: have.of(standing)?,
            ..opening.evidence(standing)?
        })
    }
}

impl Opening<'_> {
    /// What the reader is shown beside the note `standing`.
    fn evidence(&self, standing: &Standing) -> Result<Evidence, Refusal> {
        let unread = |error: io::Error| {
            Refusal::new(format!("the members' transcripts do not read: {error}"))
        };
        let (form, event) = (&standing.note.form, standing.event());
        let mut named = Vec::new();
        if let Source::Session(place) = &form.source {
            named.push(("source", place));
        }
        match &form.without {
            Without::Harm(place) => named.push(("without", place)),
            Without::Steps { first, last, .. } => named
                .extend([("without, first line", first), ("without, last line", last)]),
            Without::Said { .. } | Without::Unshown { .. } => {}
        }
        if let Some(event) = event
            && let Shown::At(place) = &event.seen
        {
            named.push(("seen", place));
        }
        let mut shown = Evidence::default();
        if let Source::Message { id, .. } = &form.source {
            let source = Opened {
                place: format!("source {id}"),
                text: self.message(id),
            };
            shown.opened.push(source.shown(&self.screen));
        }
        let mut came: Vec<Place> = Vec::new();
        if let Some(event) = event {
            let firings = Firings::of(event, self.transcripts).map_err(unread)?;
            shown.fired = Some(u32::try_from(firings.count).unwrap_or(u32::MAX));
            came.extend(firings.places.into_iter().map(|fired| Place {
                session: fired.session,
                entry: fired.entry,
                quote: fired.text,
            }));
        }
        let all = named.iter().map(|(_, place)| *place).chain(&came);
        let all = all.map(|place| (&*place.session, &*place.entry));
        let steps = Steps::of(self.transcripts, all).map_err(unread)?;
        // The note itself holds the words that it quotes.
        let mut stood = named
            .iter()
            .filter_map(|(_, place)| steps.at(&place.session, &place.entry));
        if stood.any(|around| around.is_kept(self.screen.closed)) {
            return Ok(Evidence {
                kept: true,
                ..Evidence::default()
            });
        }
        let named = named.into_iter();
        let opened = named.map(|(what, place)| self.opened(&steps, what, place));
        shown.opened.extend(opened);
        let came = came.iter();
        shown.places = came
            .map(|place| self.opened(&steps, "came at", place))
            .collect();
        Ok(shown)
    }

    fn opened(&self, steps: &Steps<'_>, what: &str, place: &Place) -> Opened {
        let around = steps.at(&place.session, &place.entry);
        let left_out = around.and_then(|around| around.left_out(&self.screen));
        let quote =
            left_out.unwrap_or_else(|| self.screen.shown(format!("\"{}\"", place.quote)));
        Opened {
            place: format!("{what}: {quote}"),
            text: around.map_or_else(
                || GONE.to_owned(),
                |around| around.clone().shown(&self.screen).to_string(),
            ),
        }
    }

    fn message(&self, id: &str) -> String {
        let sent = id
            .parse()
            .ok()
            .and_then(|id| ask::<ShowRoute>(self.daemon, &id, ANSWER).ok());
        sent.map_or_else(|| GONE.to_owned(), |sent| sent.message.text)
    }
}
