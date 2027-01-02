//! What we have already that is nearest to a note: the lines members read without any note, and the live notes. Beside it, the
//! decision that the note rests on.

use co_core::{
    ClosedTasks,
    Refusal,
    text::{
        Beginning as _,
        OneLine as _,
    },
};
use co_ledger::{
    decisions::{
        Ledger,
        Reader,
    },
    notes::{
        Notes,
        Source,
        Standing,
    },
};
use co_memory::search::Bm25;
use co_reader::{
    Opened,
    Screen,
};
use co_roles::roles::Catalog;
use co_store::store::ReadStore;

use super::{
    NEAREST,
    Reads,
    ToldLines,
    witness::SHOWN,
};
use crate::Company;

/// Where what we have stands.
pub(crate) struct Have<'h, 'c> {
    /// The company.
    pub(crate) company: &'h Company<'c>,
    /// Its store.
    pub(crate) store: &'h ReadStore,
    /// Every note.
    pub(crate) notes: &'h Notes,
    /// The tasks whose decisions the reader is not shown.
    pub(crate) closed: &'h ClosedTasks,
}

impl Have<'_, '_> {
    /// The decision that `standing` rests on, with all of the owner's words that `screen` lets through, up to [`SHOWN`]. What a
    /// note says of it is no double of it: the note brings it when it matters.
    pub(crate) fn source(
        &self,
        standing: &Standing,
        screen: &Screen<'_>,
    ) -> Result<Option<Opened>, Refusal> {
        let Source::Decision { id } = &standing.note.form.source else {
            return Ok(None);
        };
        let ledger = Ledger::of(self.store)?;
        let newest = ledger.newest();
        let Some(decision) = newest.iter().find(|decision| decision.id == *id) else {
            return Ok(None);
        };
        let text = match decision.kept_by(self.closed) {
            Some(task) => format!("(left out: it stays with the members of {task})"),
            None => {
                let words = ledger.words(decision, &Reader::anybody(self.closed.clone()));
                let (words, settles) = (words.one_line(), decision.settles.one_line());
                // Looked through before the cut, which could leave half a credential.
                let left_out = screen.left_out(&format!("{words}\n{settles}"));
                left_out.unwrap_or_else(|| {
                    format!(
                        "said {}: \"{}\" Settles: {settles}",
                        decision.said,
                        words.beginning(SHOWN)
                    )
                })
            }
        };
        Ok(Some(Opened {
            place: format!("source {id}"),
            text,
        }))
    }

    /// What is nearest to `standing`.
    pub(crate) fn of(&self, standing: &Standing) -> Result<Vec<Opened>, Refusal> {
        let form = &standing.note.form;
        let text = form.text.to_string();
        let mut have = Vec::new();
        let build = self.company.build();
        let catalog =
            Catalog::load(build).map_err(|e| Refusal::new(format!("the roles: {e}")))?;
        let told = ToldLines::of(build, catalog.roles.values().map(Reads::from));
        have.extend(told.nearest(&text, &form.roles).lines().map(|line| Opened {
            place: format!("read by members without any note, {}", line.place),
            text: line.text.clone(),
        }));
        have.extend(self.live(standing, &text));
        Ok(have)
    }

    /// The live notes nearest to `text`, the text of `standing`, without that note and those it replaces.
    fn live(&self, standing: &Standing, text: &str) -> Vec<Opened> {
        let replaced: Vec<_> = standing.note.form.replaced().collect();
        let others = self.notes.live().filter_map(|other| {
            let id = other.note.id;
            (id != standing.note.id && !replaced.contains(&id)).then(|| Opened {
                place: format!("live note {id}"),
                text: other.note.form.text.to_string(),
            })
        });
        let others: Vec<Opened> = others.collect();
        let best = Bm25::of(others.iter().map(|other| other.text.as_str()))
            .scored(text, NEAREST);
        best.into_iter().map(|(at, _)| others[at].clone()).collect()
    }
}
