//! `co memory propose`: a member's note, checked against the places it names, waits in the ledger for its reader.

mod answers;
mod have;
mod kept;
mod log;
mod opened;
mod sources;
mod told;
mod witness;

use std::{
    env,
    error::Error,
    fmt,
    fs,
    io,
    iter,
    path::Path,
};

use co_core::{
    At,
    NamesChange as _,
    NoteId,
    Refusal,
    RoleNames,
    company::OWNER,
};
use co_ledger::{
    Signature,
    decisions::{
        Decision,
        Hold,
        Ledger,
        Moment,
        Unit,
    },
    notes::{
        Event,
        Form,
        Needed,
        Notes,
        Source,
        State,
        Topic,
        Without,
        refuse_secret,
    },
};
use co_memory::search::Bm25;
use co_reader::{
    ReaderToml,
    Screen,
};
use co_roles::roles::Catalog;
use co_session::{
    session::SessionId,
    transcript::Transcript,
};
use co_store::{
    action::Action,
    roster::Roster,
    stamp::UtcDay as _,
    store::Store,
    task::{
        Listing,
        Tasks as _,
    },
};
use jiff::Timestamp;

pub use answers::{
    Answers,
    Field,
    When,
    Wrong,
};
pub(crate) use kept::{
    KEPT,
    OwnLetters,
};
pub use log::{
    Call,
    Outcome,
};
pub use sources::Sources;
pub use told::{
    Already,
    Reads,
    ToldLine,
    ToldLines,
};
pub use witness::{
    Around,
    Steps,
    Witness,
};

use crate::{
    Company,
    cmd::hook::{
        heard::{
            Fired,
            Firings,
            Transcripts,
        },
        workplace::Workplace,
    },
};
use answers::{
    Harm,
    Line,
    Said,
};
use kept::KeptTexts;
use sources::Untold;
use witness::{
    Asked,
    Found,
    Sought,
    Stood,
};

/// What a member answers beside a note.
const QUESTIONS: &str = include_str!("propose/questions.txt");
/// What the writer of a wrong line of an event may do.
const WITHOUT_EVENT: &str = "A note needs no event: leave out `on`, `has`, `or`, `lacks`, `command` and `seen`, and say in `when` \
                             when it matters";
/// What the member does once it saw where its event would have come.
const AFTER_TOLD: &str = "Did these need the note? Then send it again with --save. If not, name in `has` what somebody does \
                          there, or in `lacks` what tells these apart, and look again.\n";
/// How many of the nearest notes, decisions and lines a member sees.
const NEAREST: usize = 3;

/// The notes and the owner's decisions nearest to a member's note, each kind best first.
pub struct Nearest {
    /// The notes, each by its id.
    notes: Vec<(NoteId, String)>,
    /// The lines of the decisions.
    decisions: Vec<String>,
}

/// What a note is checked against.
pub struct Checks<'c> {
    /// The writer's session.
    pub witness: Witness,
    /// The places a source names.
    pub sources: Sources<'c>,
    /// The company's roles.
    pub roles: Vec<String>,
    /// What the company calls them.
    pub called: RoleNames,
    /// What members read without any note.
    pub told: ToldLines,
    /// Whether the daemon has each note read by itself.
    pub reads_itself: bool,
}

/// Why a note goes back to its writer.
#[derive(Debug)]
pub enum Back {
    /// Its answers that are wrong.
    Wrong(Vec<Wrong>),
    /// It could not be checked.
    Refused(Refusal),
}

/// The questions beside a member's note and what we have that is near it.
pub struct Questions<'q> {
    /// The note.
    pub note: &'q str,
    /// What is near it.
    pub nearest: &'q Nearest,
    /// The lines near it that members read without any note.
    pub already: &'q Already<'q>,
    /// What is wrong with its text, which the writer mends with the answers.
    pub wrong: Option<&'q Wrong>,
}

/// How often a note's event happened in the members' last days, and where.
pub struct Told {
    /// Its count; the places' own texts are unscreened.
    firings: Firings,
    /// Each of its places as the member may see it.
    places: Vec<Seen>,
}

/// A place the event happened at.
struct Seen {
    /// The command answered there, on one line; empty for a message.
    command: String,
    /// The text around the event's first word.
    text: String,
}

impl Nearest {
    /// The nearest to `note` of the `notes` and of the `decisions` that are not over at `moment`.
    pub fn of(
        note: &str,
        notes: &Notes,
        decisions: &Ledger,
        moment: &Moment<'_, Store>,
    ) -> Nearest {
        let standing = notes.live().chain(notes.waiting()).map(|standing| {
            let state = match standing.state {
                State::Live => "",
                _ => " (waits for its reader)",
            };
            (
                standing.note.id,
                format!("{}{state}", standing.note.form.text),
            )
        });
        let standing: Vec<(NoteId, String)> = standing.collect();
        let best = Bm25::of(standing.iter().map(|(_, text)| text.as_str()))
            .scored(note, NEAREST);
        let said = decisions.newest();
        let texts: Vec<String> = said
            .iter()
            .map(|one| format!("{} {}", one.settles, one.words))
            .collect();
        // Whether one is over reads its task, so the nearest are asked first.
        let ranked = Bm25::of(texts.iter().map(String::as_str)).scored(note, texts.len());
        let holding = ranked.into_iter().map(|(at, _)| said[at]);
        let holding = holding.filter(|decision| {
            !matches!(decisions.hold(decision, moment), Hold::Over(_))
        });
        Nearest {
            notes: best
                .into_iter()
                .map(|(at, _)| standing[at].clone())
                .collect(),
            decisions: holding.take(NEAREST).map(Decision::line).collect(),
        }
    }
}

impl fmt::Display for Nearest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.notes.is_empty() && self.decisions.is_empty() {
            return writeln!(f, "No note and no decision is near it.");
        }
        if !self.notes.is_empty() {
            writeln!(f, "The notes nearest to it:")?;
            self.notes
                .iter()
                .try_for_each(|(id, text)| writeln!(f, "  {id}: {text}"))?;
            writeln!(
                f,
                "One says the same? Then send none. Yours takes its place? Add the line `touches: replaces N-…`."
            )?;
        }
        if !self.decisions.is_empty() {
            writeln!(f, "The decisions nearest to it:")?;
            self.decisions
                .iter()
                .try_for_each(|line| writeln!(f, "  {line}"))?;
        }
        Ok(())
    }
}

impl fmt::Display for Questions<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(Wrong { why, .. }) = self.wrong {
            writeln!(f, "Mend the text as you answer: {why}.")?;
        }
        f.write_str(
            &QUESTIONS
                .replace("{OWNER}", &OWNER)
                .replace("{text}", self.note),
        )?;
        writeln!(f, "\n{}{}", self.nearest, self.already)
    }
}

impl Told {
    /// `event` over the members' `transcripts`, its places past `screen`. Refused where its own words name a closed task.
    pub fn of(
        event: &Event,
        transcripts: &Transcripts,
        screen: &Screen<'_>,
    ) -> Result<Told, Refusal> {
        let mut words = event.texts().into_iter();
        if words.any(|text| screen.closed.named(text).is_some()) {
            return Err(Refusal::new(KEPT));
        }
        let unread = |error: io::Error| {
            Refusal::new(format!("the members' transcripts do not read: {error}"))
        };
        let firings = Firings::of(event, transcripts).map_err(unread)?;
        let places = firings.places.iter();
        let places = places.map(|fired| (&*fired.session, &*fired.entry));
        let steps = Steps::of(transcripts, places).map_err(unread)?;
        let seen = |fired: &Fired| {
            let around = steps.at(&fired.session, &fired.entry)?;
            // The words are in lower case and cut, so the step's whole texts say whether they may be shown.
            Some(Seen {
                text: around
                    .left_out(screen)
                    .unwrap_or_else(|| fired.text.clone()),
                command: around.clone().shown(screen).called(),
            })
        };
        let places = firings.places.iter().filter_map(seen).collect();
        Ok(Told { firings, places })
    }
}

impl fmt::Display for Told {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Firings {
            steps,
            count,
            sessions,
            ..
        } = &self.firings;
        writeln!(
            f,
            "In the last days it would have come at {count} of {steps} calls, in {sessions} sessions."
        )?;
        for Seen { command, text } in &self.places {
            writeln!(f, "- {command}\n  {text}")?;
        }
        Ok(())
    }
}

impl From<Vec<Wrong>> for Back {
    fn from(wrong: Vec<Wrong>) -> Back {
        Back::Wrong(wrong)
    }
}

impl From<Wrong> for Back {
    fn from(wrong: Wrong) -> Back {
        Back::Wrong(vec![wrong])
    }
}

impl From<Refusal> for Back {
    fn from(refusal: Refusal) -> Back {
        Back::Refused(refusal)
    }
}

impl From<io::Error> for Back {
    fn from(error: io::Error) -> Back {
        Back::Refused(Refusal::new(format!(
            "your session's transcript does not read: {error}"
        )))
    }
}

impl From<Back> for Refusal {
    fn from(back: Back) -> Refusal {
        match back {
            Back::Refused(refusal) => refusal,
            Back::Wrong(wrong) => {
                let mut said =
                    "Nothing is kept yet. Change these lines and send the note again:\n"
                        .to_owned();
                for wrong in &wrong {
                    said += &format!("- {wrong}\n");
                }
                Refusal::new(said.trim_end())
            }
        }
    }
}

impl Back {
    /// The refusal of a whole note: a wrong line of its event may go with the event.
    fn of_note(self) -> Refusal {
        let is_of_event = matches!(&self, Back::Wrong(wrong)
            if wrong.iter().any(|wrong| wrong.field.is_of_event()));
        let refusal = Refusal::from(self);
        match is_of_event {
            true => Refusal::new(format!("{}\n{WITHOUT_EVENT}", refusal.reason())),
            false => refusal,
        }
    }
}

/// A form whose lines stand, and the event that its writer names.
pub struct Drafted {
    /// The form.
    pub form: Form,
    /// The event; none where its words alone find the note.
    pub event: Option<Event>,
}

/// The parts of a form that read, and what is wrong with the others.
#[derive(Default)]
struct Reading(Vec<Wrong>);

impl Reading {
    /// The part, or its fault among the others.
    fn part<T>(&mut self, read: Result<T, Wrong>) -> Option<T> {
        read.map_err(|wrong| self.0.push(wrong)).ok()
    }
}

/// One call of the command.
pub struct Proposal<'p> {
    /// What the member sent.
    pub body: &'p str,
    /// The task it works on.
    pub task: Option<String>,
    /// Whether to keep one with an event that the member names: it saw where that would have come.
    pub save: bool,
}

/// What the command reads and writes.
pub struct Desk<'d> {
    /// The company's store, open to write.
    pub store: &'d Store,
    /// The credentials no note may hold, and what of the other members' texts the member is not shown.
    pub screen: Screen<'d>,
    /// The members' transcripts.
    pub transcripts: &'d Transcripts,
    /// The folder of the memory commands' logs.
    pub folder: &'d Path,
    /// Where the member works; none when nothing shows it.
    pub workplace: Option<Workplace>,
    /// The member.
    pub by: String,
    /// What its conversation knows and works on, each by its name, and the tasks of the changes that it reviews.
    pub works_on: Vec<String>,
    /// The time.
    pub now: At,
}

impl Proposal<'_> {
    /// The call by the member that runs co, its answer as [`Proposal::run`] gives it.
    pub fn of(
        self,
        company: &Company<'_>,
        store: &Store,
        folder: &Path,
    ) -> Result<String, Refusal> {
        let refused =
            |what: &str, error: &dyn Error| Refusal::new(format!("{what}: {error}"));
        let transcripts = Transcripts::of(company, store)?;
        let session = company.conversation(store)?;
        let session = session
            .ok_or_else(|| Refusal::new("run it inside your Claude Code session"))?;
        let id = session
            .parse::<SessionId>()
            .map_err(|e| refused("your session", &e))?;
        let transcript = Transcript::of_session(&transcripts.projects, &id)
            .map_err(|e| refused("your transcript", &e))?
            .ok_or_else(|| Refusal::new("your session has no transcript yet"))?;
        let github = company.github()?;
        let docs = company.build().decisions_md();
        let rulings =
            fs::read_to_string(&docs).map_err(|e| refused("docs/decisions.md", &e))?;
        let catalog =
            Catalog::load(company.build()).map_err(|e| refused("the roles", &e))?;
        let checks = Checks {
            witness: Witness {
                session,
                transcript: transcript.path().to_owned(),
            },
            sources: Sources {
                decisions: Ledger::of(store).map_err(|e| refused("the decisions", &e))?,
                rulings: Unit::of_decisions_md(&rulings),
                daemon: company.daemon()?,
                github: &github,
            },
            told: ToldLines::of(company.build(), catalog.roles.values().map(Reads::from)),
            reads_itself: ReaderToml::of(company.build())
                .is_ok_and(|reader| reader.dollars_a_day.is_some()),
            roles: catalog.roles.into_keys().collect(),
            called: company
                .build()
                .role_names()
                .map_err(|e| refused("the roles", &e))?,
        };
        let folder_now = env::current_dir().map_err(|e| refused("your folder", &e))?;
        let workplace = Workplace::of(
            transcript.path(),
            iter::empty(),
            &folder_now,
            company.home()?,
        )
        .map_err(|e| refused("your transcript", &e))?;
        let closed = company
            .build()
            .closed_tasks()
            .map_err(|e| refused("the closed tasks", &e))?;
        let roster = Roster::of(store)?;
        let before: Vec<&Action> = roster
            .has_before_it(&company.session()?.id, &checks.witness.session)
            .collect();
        // The key of a review names no task.
        let reviewed = |tasks: &Listing| {
            let changes = before.iter().filter_map(|action| action.act.change());
            let tasks = changes.filter_map(|change| tasks.task_of(&change.subject()));
            tasks.map(|task| task.id.clone()).collect()
        };
        let reviewed: Vec<String> =
            match before.iter().any(|one| one.act.change().is_some()) {
                true => reviewed(&store.tasks()?),
                false => Vec::new(),
            };
        let desk = Desk {
            store,
            screen: Screen {
                approvals: &company.config()?.approvals,
                closed: &closed,
            },
            transcripts: &transcripts,
            folder,
            workplace,
            by: company.caller(store)?,
            works_on: before
                .iter()
                .map(ToString::to_string)
                .chain(reviewed)
                .collect(),
            now: At::from(company.now()),
        };
        self.run(&desk, &checks)
    }

    /// What the member reads: the questions, the places its event would have come at, or the note's id once it waits
    /// for its reader. A refusal names every line that is wrong.
    pub fn run(self, desk: &Desk<'_>, checks: &Checks<'_>) -> Result<String, Refusal> {
        // Before anything of it is kept, in a log too.
        refuse_secret([self.body], desk.screen.approvals)?;
        let kept = KeptTexts {
            closed: desk.screen.closed,
            decisions: &checks.sources.decisions,
            letters: &OwnLetters(checks.sources.daemon),
        };
        if kept.any(self.task.iter().chain(&desk.works_on).map(String::as_str)) {
            return Err(Refusal::new(KEPT));
        }
        let answers = Answers::from(self.body);
        if answers.only_the_note() {
            let wrong = answers.text().err();
            if let Some(wrong) = &wrong
                && answers.note().is_empty()
            {
                return Err(Back::from(wrong.clone()).into());
            }
            let notes = Notes::of(desk.store)?;
            // A note is for every member, so the decisions beside it are those that anybody may read.
            let decisions = checks.sources.decisions.clone();
            let decisions =
                decisions.shown(|task| desk.screen.closed.named(task).is_none());
            let moment = Moment::at(desk.store, Timestamp::from(desk.now).utc_day());
            desk.log(Outcome::Asked);
            return Ok(Questions {
                note: answers.note(),
                nearest: &Nearest::of(answers.note(), &notes, &decisions, &moment),
                already: &checks.told.nearest(answers.note(), &[]),
                wrong: wrong.as_ref(),
            }
            .to_string());
        }
        let drafted = checks.form(&answers).inspect_err(|back| {
            if let Back::Wrong(wrong) = back {
                desk.log(Outcome::Back {
                    fields: wrong.iter().map(|wrong| wrong.field.name()).collect(),
                });
            }
        });
        let Drafted { mut form, event } = drafted.map_err(Back::of_note)?;
        if kept.holds(&form, event.as_ref())? {
            desk.log(Outcome::Back {
                fields: vec![answers.given_in(Field::Source).name()],
            });
            return Err(Refusal::new(KEPT));
        }
        let quoted = Steps::quoted(&form, event.as_ref());
        let places = quoted
            .iter()
            .map(|(_, place)| (&*place.session, &*place.entry));
        let steps = Steps::of(desk.transcripts, places).map_err(Back::from)?;
        if let Some(place) = steps.kept(&quoted, desk.screen.closed) {
            desk.log(Outcome::Back {
                fields: vec![answers.given_in(Field::Source).name()],
            });
            return Err(Refusal::new(format!(
                "{KEPT}. The step that holds {:?} names it: quote another place",
                place.quote
            )));
        }
        let told = match &event {
            None => String::new(),
            Some(event) => {
                let told = Told::of(event, desk.transcripts, &desk.screen)?;
                if !self.save {
                    let already = checks.told.nearest(answers.note(), &form.roles);
                    desk.log(Outcome::Shown);
                    return Ok(format!("{already}{told}{AFTER_TOLD}"));
                }
                told.to_string()
            }
        };
        form.learned_in = desk
            .workplace
            .as_ref()
            .map(|place| place.repository.to_string());
        let form = form.checked(desk.screen.approvals)?;
        let kept = desk.store.write(|write| {
            let notes = Notes::of(&*write)?;
            // Sent again: the first call was cut before its answer.
            let same = notes.same(&form, &desk.by).cloned();
            let standing = match same {
                Some(standing) => standing,
                None => {
                    let (standing, line) =
                        notes.add(form.clone(), &desk.by, self.task.clone(), desk.now)?;
                    write.add_rows(&[line], "note")?;
                    standing
                }
            };
            // One that is live has its reader's word on its event.
            if let Some(event) = &event
                && standing.state == State::Waiting
                && standing.event() != Some(event)
            {
                let signature = Signature {
                    by: &desk.by,
                    at: desk.now,
                };
                let (_, line) = Notes::of(&*write)?.give_moment(
                    standing.note.id,
                    event.clone(),
                    signature,
                    desk.screen.approvals,
                )?;
                write.add_rows(&[line], "note moment")?;
            }
            Ok::<_, Refusal>(standing)
        })?;
        let id = kept.note.id;
        if kept.state == State::Live {
            desk.log(Outcome::Kept { id });
            return Ok(format!(
                "{id} says this already and is live, so nothing changed. `co note moment {id}` gives it another event.\n"
            ));
        }
        desk.log(Outcome::Kept { id });
        let learned = desk.workplace.as_ref();
        let learned =
            learned.map_or_else(String::new, |place| format!("learned in {place}\n"));
        let next = match checks.reads_itself {
            true => "Its reader reads it soon, and one of your next turns tells you what it says: you have nothing to run.".to_owned(),
            false => format!("Run `co memory read {id}` in the background: it tells you what its reader says."),
        };
        Ok(format!("{told}kept {id}\n{learned}{next}\n"))
    }
}

impl Desk<'_> {
    /// Adds the call to the log. A log that does not write costs the member nothing.
    fn log(&self, outcome: Outcome) {
        let call = Call {
            at: self.now,
            by: self.by.clone(),
            outcome,
        };
        if let Err(error) = call.log(self.folder) {
            tracing::warn!(%error, "the call was not logged");
        }
    }
}

impl Checks<'_> {
    /// The form `answers` give and the event that brings it, once every line they name stands where they say; else
    /// everything wrong with them.
    pub fn form(&self, answers: &Answers) -> Result<Drafted, Back> {
        self.drafted(answers).map_err(|back| match back {
            Back::Wrong(wrong) => {
                let mut told: Vec<Wrong> = Vec::new();
                for Wrong { field, why, .. } in wrong {
                    let wrong = answers.wrong(field, why);
                    // One line may answer for several fields, and only some of them show it as it was written.
                    let same = told
                        .iter_mut()
                        .find(|one| one.field == wrong.field && one.why == wrong.why);
                    match same {
                        Some(one) => one.wrote = one.wrote.take().or(wrong.wrote),
                        None => told.push(wrong),
                    }
                }
                Back::Wrong(told)
            }
            Back::Refused(refusal) => Back::Refused(refusal),
        })
    }

    fn drafted(&self, answers: &Answers) -> Result<Drafted, Back> {
        let mut reading = Reading::default();
        let text = reading.part(answers.text());
        let when = reading.part(answers.when());
        let named = reading.part(answers.named());
        let program = reading.part(answers.program());
        let harm = reading.part(answers.without());
        let said = reading.part(answers.source());
        let touches = reading.part(answers.touches());
        let roles = reading.part(self.known(answers.roles()));
        let repositories = reading.part(answers.repositories());

        let mut sought = Sought::default();
        if let Some(Some(When {
            event,
            seen: Some(line),
        })) = &named
        {
            sought.line(Asked::Seen, line, Some(event));
        }
        let quote = answers.quote().ok();
        let quote = quote.filter(|_| matches!(said, Some(Said::Session)));
        match &harm {
            Some(Harm::Line(Line::Quoted(line)) | Harm::Told(line)) => {
                sought.line(Asked::Harm, line, None)
            }
            Some(Harm::Search(first, last)) => {
                sought.line(Asked::Harm, first, None);
                sought.line(Asked::Last, last, None);
            }
            _ => {}
        }
        if let Some(quote) = quote {
            sought.line(Asked::Source, quote, None);
        }
        let stood = self.witness.find(&sought)?;

        let event = named.and_then(|named| {
            let event = named.map(|named| reading.part(stood.event(named)));
            event.map_or(Some(None), |event| event.map(Some))
        });
        let needed = when
            .zip(event.as_ref())
            .and_then(|(when, event)| match when {
                Some(when) => Some(Needed::Topic(Topic::when(when))),
                None => event.clone().map(Needed::Event),
            });
        let without = harm
            .map(|harm| self.without(harm, &stood))
            .and_then(|read| reading.part(read));
        let source = match said.map(|said| self.source(&said, answers, &stood)) {
            Some(Err(Untold::Refused(refusal))) => return Err(refusal.into()),
            Some(Err(Untold::Wrong(wrong))) => reading.part(Err(wrong)),
            Some(Ok(source)) => Some(source),
            None => None,
        };
        let first = text.zip(needed.zip(event)).zip(without).zip(source);
        let rest = program.zip(touches).zip(roles).zip(repositories);
        match first.zip(rest) {
            Some((
                (((text, (needed, event)), without), source),
                (((program, touches), roles), repositories),
            )) => {
                let form = Form {
                    text,
                    needed,
                    program,
                    without,
                    source,
                    touches,
                    roles,
                    repositories,
                    learned_in: None,
                };
                Ok(Drafted { form, event })
            }
            None => Err(reading.0.into()),
        }
    }

    /// The step `found` that shows the harm `line`; else what its writer says.
    fn shown(found: Option<&Found>, line: &str) -> Without {
        match found {
            Some(found) => Without::Harm(found.place.clone()),
            None => Without::Unshown {
                why: format!("no step of the session holds it, its writer says: {line}"),
            },
        }
    }

    /// What happened without the note, at the lines `stood` found.
    fn without(&self, harm: Harm, stood: &Stood) -> Result<Without, Wrong> {
        match harm {
            Harm::Said(id) => self
                .sources
                .decision(id, Field::Without)
                .map(|()| Without::Said { id }),
            Harm::Line(Line::Unshown { why }) => Ok(Without::Unshown { why }),
            Harm::Line(Line::Quoted(line)) => {
                Ok(Checks::shown(stood.at(Asked::Harm).ok(), &line))
            }
            // A command of the writer's own that holds it shows nothing.
            Harm::Told(line) => {
                let found = stood.at(Asked::Harm).ok();
                Ok(Checks::shown(found.filter(|found| !found.called), &line))
            }
            Harm::Search(..) => {
                let (first, last) = (stood.at(Asked::Harm)?, stood.at(Asked::Last)?);
                let after = last.step.checked_sub(first.step).ok_or_else(|| {
                    Field::Without.wrong("the last line stands before the first")
                })?;
                Ok(Without::Steps {
                    first: first.place.clone(),
                    last: last.place.clone(),
                    count: u32::try_from(after + 1).unwrap_or(u32::MAX),
                })
            }
        }
    }

    /// Where the note is said. What a member called or wrote themself says nothing by itself: the source it names does,
    /// where it names one that stands.
    fn source(
        &self,
        said: &Said,
        answers: &Answers,
        stood: &Stood,
    ) -> Result<Source, Untold> {
        if !matches!(said, Said::Session) {
            return self.sources.source(said, answers.quote());
        }
        answers.quote()?;
        let found = stood.at(Asked::Source);
        // A sentence of their own, which the session holds because they wrote it there, is no place either.
        if !answers.names_place() && !found.as_ref().is_ok_and(|found| !found.called) {
            return Err(Field::Proof
                .wrong(
                    "no line names the place that shows the note is true: a file, a link, a P-…, or `session:` and the words that \
                     a command answered",
                )
                .into());
        }
        let found = found?;
        let named = found
            .called
            .then(|| self.sources.named_in(&found.place.quote))
            .flatten();
        Ok(named.unwrap_or_else(|| Source::Session(found.place.clone())))
    }

    /// `roles`, when the company has each.
    fn known(&self, roles: Vec<String>) -> Result<Vec<String>, Wrong> {
        let keyed =
            |role: String| self.called.key(&role).map(str::to_owned).unwrap_or(role);
        let roles: Vec<String> = roles.into_iter().map(keyed).collect();
        match roles.iter().find(|role| !self.roles.contains(role)) {
            Some(role) => {
                let ours: Vec<&str> = self
                    .roles
                    .iter()
                    .map(|role| self.called.called(role))
                    .collect();
                let ours = ours.join(", ");
                Err(Field::Roles
                    .wrong(format!("there is no role {role:?}; ours are {ours}")))
            }
            None => Ok(roles),
        }
    }
}
