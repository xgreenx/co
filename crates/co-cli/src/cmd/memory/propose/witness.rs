//! The writer's own session, where the lines a note rests on stand.

use std::{
    collections::BTreeMap,
    fmt,
    io,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::OneLine as _;
use co_ledger::notes::{
    Event,
    Place,
    Quotation,
    Shown,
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
/// The most characters shown of one text of a step.
const SHOWN: usize = 1_500;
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

    /// The event a note is needed at, its line found and the event seen there.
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

impl Around {
    /// The step at `entry` of `session` in its conversation, which lies among `transcripts`; none when no such step is kept.
    pub fn entry(
        transcripts: &Transcripts,
        session: &str,
        entry: &str,
    ) -> io::Result<Option<Around>> {
        let Ok(id) = session.parse::<SessionId>() else {
            return Ok(None);
        };
        let own = Transcript::of_session(&transcripts.projects, &id)?;
        let own = own.map(|own| Around::read(own.path(), entry)).transpose()?;
        if let Some(around) = own.flatten() {
            return Ok(Some(around));
        }
        for path in transcripts.of_step(entry)? {
            if let Some(around) = Around::read(&path, entry)? {
                return Ok(Some(around));
            }
        }
        Ok(None)
    }

    /// The step at `entry` of the `transcript`; none when it holds no such step.
    fn read(transcript: &Path, entry: &str) -> io::Result<Option<Around>> {
        let mut around = Around::default();
        let mut passed = false;
        Step::each(transcript, |step| {
            if step.entry == entry {
                // An entry holds the answer of each call made at once.
                around.step.extend(step.said);
                passed = true;
            } else if !passed {
                around.before = step.said;
            } else if around.after.is_empty() {
                around.after = step.said;
            }
        })?;
        Ok(passed.then_some(around))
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
