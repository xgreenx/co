//! The writer's own session, where the lines a note rests on stand.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    io,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::{
    ClosedTasks,
    OneLine as _,
};
use co_ledger::notes::{
    Event,
    Form,
    Place,
    Quotation,
    Shown,
    Source,
    Without,
};
use co_reader::Screen;
use co_session::{
    session::SessionId,
    transcript::Transcript,
};

use super::answers::{
    Field,
    When,
    Wrong,
};
use crate::cmd::hook::heard::{
    Missed,
    Step,
    Transcripts,
};

/// Stands in the command that proposes a note, whose text holds every line the note quotes.
const PROPOSES: &str = "memory propose";
/// The most characters shown of one text that is opened beside a note.
pub(crate) const SHOWN: usize = 1_500;
/// The most characters shown of a command on one line.
const COMMAND: usize = 160;

/// A session and its transcript.
pub struct Witness {
    /// The session's id.
    pub session: String,
    /// Its transcript.
    pub transcript: PathBuf,
}

/// What a line was given for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Asked {
    /// Where the event happened.
    Seen,
    /// The harm, or a search's first line.
    Harm,
    /// A search's last line.
    Last,
    /// What says that the note is true.
    Source,
}

/// Lines to look for in a session.
#[derive(Default)]
pub struct Sought<'s>(Vec<(Asked, String, Quotation, Option<&'s Event>)>);

/// The lines a session holds.
pub struct Stood(BTreeMap<Asked, Found>);

/// Where a line stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    /// The entry and the line's words.
    pub place: Place,
    /// Which step of the session holds it, from 0.
    pub step: usize,
    /// Why the event it was looked for with does not happen there; none when it does, or no event was given.
    pub missed: Option<Missed>,
    /// Whether it stands in what the session called, and not in what the call answered.
    pub called: bool,
}

/// A step of a session with the one before it and the one after it, each by its texts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Around {
    before: Vec<String>,
    step: Vec<String>,
    after: Vec<String>,
}

/// Steps of the members' sessions, by their sessions and then by their entries.
#[derive(Debug, Default)]
pub struct Steps<'p>(BTreeMap<&'p str, BTreeMap<&'p str, Around>>);

impl<'s> Sought<'s> {
    /// Looks for `quote` too, best where `event` happens.
    pub fn line(&mut self, asked: Asked, quote: &str, event: Option<&'s Event>) {
        self.0
            .push((asked, quote.to_owned(), Quotation::of(quote), event));
    }
}

impl Asked {
    /// The form's line that gives it.
    fn field(self) -> Field {
        match self {
            Asked::Seen => Field::Seen,
            Asked::Harm | Asked::Last => Field::Without,
            Asked::Source => Field::Quote,
        }
    }
}

impl Stood {
    /// Where the line given for `asked` stands.
    pub fn at(&self, asked: Asked) -> Result<&Found, Wrong> {
        self.0.get(&asked).ok_or_else(|| asked.field().absent())
    }

    /// The event that the writer names, its line found and the event seen there.
    pub fn event(&self, when: When) -> Result<Event, Wrong> {
        let When { event, seen } = when;
        if seen.is_none() {
            return Ok(event);
        }
        let found = self.at(Asked::Seen)?;
        if let Some(missed) = &found.missed {
            return Err(Field::Seen
                .wrong(format!("the event does not happen at this line: {missed}")));
        }
        Ok(Event {
            seen: Shown::At(found.place.clone()),
            ..event
        })
    }
}

impl Witness {
    /// Each line of `sought` where it stands: the first step where its event happens, else the first that holds it.
    pub fn find(&self, sought: &Sought<'_>) -> io::Result<Stood> {
        let mut stood: BTreeMap<Asked, Found> = BTreeMap::new();
        if sought.0.is_empty() {
            return Ok(Stood(stood));
        }
        let mut steps = 0;
        Step::each(&self.transcript, |step| {
            let at = steps;
            steps += 1;
            if step
                .said
                .first()
                .is_some_and(|called| called.contains(PROPOSES))
            {
                return;
            }
            for (asked, quote, words, event) in &sought.0 {
                if stood.get(asked).is_some_and(|found| found.missed.is_none()) {
                    continue;
                }
                let Some(told) = step.said.iter().rposition(|text| words.stands_in(text))
                else {
                    continue;
                };
                let missed = event.and_then(|event| step.heard.missed(event));
                if missed.is_none() || !stood.contains_key(asked) {
                    let place = Place {
                        session: self.session.clone(),
                        entry: step.entry.clone(),
                        quote: quote.clone(),
                    };
                    stood.insert(
                        *asked,
                        Found {
                            place,
                            step: at,
                            missed,
                            called: told + 1 < step.said.len(),
                        },
                    );
                }
            }
        })?;
        Ok(Stood(stood))
    }
}

impl<'p> Steps<'p> {
    /// Those at `places`, each a session and an entry of its conversation, which lies among `transcripts`. A place whose step
    /// is not kept is left out. Each transcript is searched once for all of them.
    pub fn of(
        transcripts: &Transcripts,
        places: impl IntoIterator<Item = (&'p str, &'p str)>,
    ) -> io::Result<Steps<'p>> {
        let mut sessions: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        for (session, entry) in places {
            sessions.entry(session).or_default().insert(entry);
        }
        let mut steps: BTreeMap<&str, BTreeMap<&str, Around>> = BTreeMap::new();
        let mut missing: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for (session, entries) in sessions {
            let Ok(id) = session.parse::<SessionId>() else {
                continue;
            };
            let own = Transcript::of_session(&transcripts.projects, &id)?;
            let own = own.map(|own| Around::read(own.path(), &entries));
            let own = own.transpose()?.unwrap_or_default();
            for entry in entries {
                if !own.contains_key(entry) {
                    missing.entry(entry).or_default().push(session);
                }
            }
            steps.insert(session, own);
        }
        let wanted = missing.keys().copied().collect();
        for (path, mut named) in transcripts.of_steps(&wanted)? {
            named.retain(|entry| missing.contains_key(entry));
            if named.is_empty() {
                continue;
            }
            for (entry, around) in Around::read(&path, &named)? {
                for session in missing.remove(entry).unwrap_or_default() {
                    let steps = steps.entry(session).or_default();
                    steps.insert(entry, around.clone());
                }
            }
        }
        Ok(Steps(steps))
    }

    /// The places of the members' sessions that `form` and the `event` beside it quote, each by the line that gives it.
    pub(crate) fn quoted<'f>(
        form: &'f Form,
        event: Option<&'f Event>,
    ) -> Vec<(&'static str, &'f Place)> {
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
        named
    }

    /// The first of the `quoted` places whose step names one of the `closed` tasks.
    pub(crate) fn kept<'f>(
        &self,
        quoted: &[(&str, &'f Place)],
        closed: &ClosedTasks,
    ) -> Option<&'f Place> {
        let mut places = quoted.iter().map(|(_, place)| *place);
        places.find(|place| {
            let step = self.at(&place.session, &place.entry);
            step.is_some_and(|step| step.is_kept(closed))
        })
    }

    /// The step at `entry` of `session`; none when no such step is kept.
    pub fn at(&self, session: &str, entry: &str) -> Option<&Around> {
        self.0.get(session)?.get(entry)
    }
}

impl Around {
    /// The steps at `entries` of the `transcript`, by their entries, without those that it does not hold.
    fn read<'e>(
        transcript: &Path,
        entries: &BTreeSet<&'e str>,
    ) -> io::Result<BTreeMap<&'e str, Around>> {
        let mut found: BTreeMap<&str, Around> = BTreeMap::new();
        let mut last = Vec::new();
        Step::each(transcript, |step| {
            for (entry, around) in &mut found {
                if step.entry != *entry && around.after.is_empty() {
                    around.after.clone_from(&step.said);
                }
            }
            if let Some(entry) = entries.get(&*step.entry) {
                let around = found.entry(entry).or_insert_with(|| Around {
                    before: last.clone(),
                    ..Around::default()
                });
                // An entry holds the answer of each call made at once.
                around.step.extend_from_slice(&step.said);
            }
            last = step.said;
        })?;
        Ok(found)
    }

    /// It with the texts `screen` leaves out said so.
    pub fn shown(self, screen: &Screen<'_>) -> Around {
        let shown = |texts: Vec<String>| {
            texts.into_iter().map(|text| screen.shown(text)).collect()
        };
        Around {
            before: shown(self.before),
            step: shown(self.step),
            after: shown(self.after),
        }
    }

    /// What stands for words of the step itself where `screen` leaves out one of its texts.
    pub fn left_out(&self, screen: &Screen<'_>) -> Option<String> {
        self.step.iter().find_map(|text| screen.left_out(text))
    }

    /// Whether the step itself names one of the `closed` tasks.
    fn is_kept(&self, closed: &ClosedTasks) -> bool {
        self.step.iter().any(|text| closed.named(text).is_some())
    }

    /// What was called there, on one line.
    pub fn called(&self) -> String {
        let called = self.step.first().map_or("", String::as_str);
        let line = called.one_line();
        line.chars().take(COMMAND).collect()
    }
}

impl fmt::Display for Around {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (name, said) in [
            ("before", &self.before),
            ("there", &self.step),
            ("after", &self.after),
        ] {
            for text in said {
                writeln!(
                    f,
                    "[{name}] {}",
                    text.chars().take(SHOWN).collect::<String>()
                )?;
            }
        }
        Ok(())
    }
}
