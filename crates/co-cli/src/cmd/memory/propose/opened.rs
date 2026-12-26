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
use co_ledger::notes::{
    Notes,
    Place,
    Shown,
    Source,
    Standing,
    Without,
};
use co_messages::envelope::ShowRoute;
use co_reader::{
    Opened,
    Screen,
};
use co_store::store::ReadStore;

use super::{
    have::Have,
    witness::Around,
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
        for (what, place) in named {
            shown.opened.push(self.opened(what, place).map_err(unread)?);
        }
        if let Some(event) = event {
            let firings = Firings::of(event, self.transcripts).map_err(unread)?;
            shown.fired = Some(u32::try_from(firings.count).unwrap_or(u32::MAX));
            for fired in firings.places {
                let place = Place {
                    session: fired.session,
                    entry: fired.entry,
                    quote: fired.text,
                };
                shown
                    .places
                    .push(self.opened("came at", &place).map_err(unread)?);
            }
        }
        Ok(shown)
    }

    fn opened(&self, what: &str, place: &Place) -> io::Result<Opened> {
        let around =
            Around::entry(&self.transcripts.projects, &place.session, &place.entry)?;
        let left_out = around
            .as_ref()
            .and_then(|around| around.left_out(&self.screen));
        let quote =
            left_out.unwrap_or_else(|| self.screen.shown(format!("\"{}\"", place.quote)));
        Ok(Opened {
            place: format!("{what}: {quote}"),
            text: around.map_or_else(
                || GONE.to_owned(),
                |around| around.shown(&self.screen).to_string(),
            ),
        })
    }

    fn message(&self, id: &str) -> String {
        let sent = id
            .parse()
            .ok()
            .and_then(|id| ask::<ShowRoute>(self.daemon, &id, ANSWER).ok());
        sent.map_or_else(|| GONE.to_owned(), |sent| sent.message.text)
    }
}
