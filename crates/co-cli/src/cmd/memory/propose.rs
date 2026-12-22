//! `co memory propose`: a member's note, checked against the places it names, waits in the ledger for its reader.

mod answers;
mod have;
mod log;
mod opened;
mod sources;
mod told;
mod witness;

use std::error::Error;
use std::fmt::{self, Write as _};
use std::path::{Path, PathBuf};
use std::{env, fs, io, iter};

use co_core::company::OWNER;
use co_core::{Approvals, At, Refusal};
use co_github::Gh;
use co_ledger::decisions::{Ledger, Unit};
use co_ledger::notes::{self, Event, Form, Known, Needed, Notes, Source, State, Touch, Without};
use co_memory::search::Bm25;
use co_memory::{FactFile, Facts, Passage, PassageOf};
use co_reader::Screen;
use co_roles::roles::Catalog;
use co_session::session::SessionId;
use co_session::transcript::Transcript;
use co_store::store::Store;

pub use answers::{Answers, Field, When, Wrong};
pub use log::{Call, Outcome};
pub use sources::Sources;
pub use told::{Already, ToldLine, ToldLines};
pub use witness::{Around, Witness};

use crate::Company;
use crate::cmd::hook::heard::{Fired, Firings, Transcripts};
use crate::cmd::hook::workplace::Workplace;
use crate::cmd::ledger::LedgerError;
use answers::{Harm, Line, Said};
use sources::Untold;
use witness::{Asked, Sought, Stood};

/// What a member answers beside a note.
const QUESTIONS: &str = include_str!("propose/questions.txt");
/// What the member does once it saw where its event would have come.
const AFTER_TOLD: &str = "Did these need the note? Then send it again with --save. If not, name in `has` what somebody does \
                          there, or in `lacks` what tells these apart, and look again.\n";
/// How many of the nearest notes a member sees.
const NEAREST: usize = 3;

/// A note's nearest neighbours among the notes and the memories we have, best first.
pub struct Nearest(Vec<(String, String)>);

/// What a note is checked against.
pub struct Checks<'c> {
    /// The writer's session.
    pub witness: Witness,
    /// The places a source names.
    pub sources: Sources<'c>,
    /// The memories the member may see, each by its id.
    pub memories: &'c [(String, String)],
    /// The company's roles.
    pub roles: Vec<String>,
    /// What members read without any note.
    pub told: ToldLines,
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
    /// The nearest to `note` of the `notes` that are not over and the `memories`, each by its id.
    pub fn of(note: &str, notes: &Notes, memories: &[(String, String)]) -> Nearest {
        let standing = notes.live().chain(notes.waiting()).map(|standing| {
            let state = match standing.state {
                State::Live => "",
                _ => " (waits for its reader)",
            };
            (
                standing.note.id.to_string(),
                format!("{}{state}", standing.note.form.text),
            )
        });
        let known: Vec<(String, String)> = standing.chain(memories.iter().cloned()).collect();
        let search = Bm25::of(known.iter().map(|(_, text)| text.as_str()));
        let best = search.scored(note, NEAREST);
        Nearest(best.into_iter().map(|(at, _)| known[at].clone()).collect())
    }
}

impl fmt::Display for Nearest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0.is_empty() {
            return writeln!(f, "Nothing we have is near it.");
        }
        writeln!(f, "Nearest to it, of what we have:")?;
        self.0.iter().try_for_each(|(id, text)| writeln!(f, "  {id}: {text}"))
    }
}

impl fmt::Display for Questions<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "{}{}", self.nearest, self.already)?;
        f.write_str(&QUESTIONS.replace("{OWNER}", OWNER).replace("{text}", self.note))
    }
}

impl Told {
    /// `event` over the members' `transcripts`, its places past `screen`.
    pub fn of(event: &Event, transcripts: &Transcripts, screen: &Screen<'_>) -> io::Result<Told> {
        let firings = Firings::of(event, transcripts)?;
        let seen = |fired: &Fired| {
            let around = Around::entry(&transcripts.projects, &fired.session, &fired.entry)?;
            // The words are in lower case and cut, so the step's whole texts say whether they may be shown.
            Ok(around.map(|around| Seen {
                text: around.left_out(screen).unwrap_or_else(|| fired.text.clone()),
                command: around.shown(screen).called(),
            }))
        };
        let places = firings.places.iter().filter_map(|fired| seen(fired).transpose());
        let places = places.collect::<io::Result<_>>()?;
        Ok(Told { firings, places })
    }
}

impl fmt::Display for Told {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Firings {
            steps, count, sessions, ..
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
                let mut said = "Nothing is kept yet. Change these lines and send the note again:\n".to_owned();
                for wrong in wrong {
                    writeln!(said, "- {wrong}").expect("a string takes every write");
                }
                Refusal::new(said.trim_end())
            }
        }
    }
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
    /// Whether it saw where its event would have come.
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
    /// The time.
    pub now: At,
}

impl Proposal<'_> {
    /// The call by the member that runs co, its answer as [`Proposal::run`] gives it.
    pub fn of(self, company: &Company<'_>, store: &Store, folder: &Path) -> Result<String, Refusal> {
        let refused = |what: &str, error: &dyn Error| Refusal::new(format!("{what}: {error}"));
        let transcripts = Transcripts::of(company, store)?;
        let session = company.conversation()?;
        let session = session.ok_or_else(|| Refusal::new("run it inside your Claude Code session"))?;
        let id = session.parse::<SessionId>().map_err(|e| refused("your session", &e))?;
        let transcript = Transcript::of_session(&transcripts.projects, &id)
            .map_err(|e| refused("your transcript", &e))?
            .ok_or_else(|| Refusal::new("your session has no transcript yet"))?;
        let main = company.main_checkout()?;
        let real = company.env().clone().real();
        let tool = |name: &str| real.which_real(name, &main).unwrap_or_else(|| PathBuf::from(name));
        let github = Gh::new(tool("gh"), tool("git"));
        let docs = company.build().path().join("..").join("docs").join("decisions.md");
        let rulings = fs::read_to_string(&docs).map_err(|e| refused("docs/decisions.md", &e))?;
        let memories = company.home()?.work().join("memory").join("store");
        let memories = match FactFile::open(&memories) {
            Ok(facts) => {
                let shown = facts.passages_for(&company.held_roles(store)?);
                let text = |passage: Passage| match passage.of {
                    PassageOf::Fact(id) => facts.fact(id).map(|fact| (id.to_string(), fact.text.clone())),
                    PassageOf::Entity(_) => None,
                };
                shown.into_iter().filter_map(text).collect()
            }
            Err(error) => {
                tracing::warn!(%error, "the memory store does not read");
                Vec::new()
            }
        };
        let roles: Vec<String> = Catalog::load(company.build())
            .map_err(|e| refused("the roles", &e))?
            .roles
            .into_keys()
            .collect();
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
            memories: &memories,
            told: ToldLines::of(company.build(), &roles),
            roles,
        };
        let folder_now = env::current_dir().map_err(|e| refused("your folder", &e))?;
        let workplace = Workplace::of(transcript.path(), iter::empty(), &folder_now, company.home()?)
            .map_err(|e| refused("your transcript", &e))?;
        let closed = company
            .build()
            .closed_tasks()
            .map_err(|e| refused("the closed tasks", &e))?;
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
            now: At::from(company.now()),
        };
        self.run(&desk, &checks)
    }

    /// What the member reads: the questions, the places its event would have come at, or the note's id once it waits
    /// for its reader. A refusal names every line that is wrong.
    pub fn run(self, desk: &Desk<'_>, checks: &Checks<'_>) -> Result<String, Refusal> {
        Checks::clean(self.body, desk.screen.approvals)?;
        let answers = Answers::from(self.body);
        if answers.only_the_note() {
            answers.text().map_err(|wrong| Refusal::from(Back::from(wrong)))?;
            let notes = Notes::of(desk.store).map_err(|e| Refusal::new(e.to_string()))?;
            desk.log(Outcome::Asked);
            return Ok(Questions {
                note: answers.note(),
                nearest: &Nearest::of(answers.note(), &notes, checks.memories),
                already: &checks.told.nearest(answers.note(), &[]),
            }
            .to_string());
        }
        let mut form = checks.form(&answers).inspect_err(|back| {
            if let Back::Wrong(wrong) = back {
                desk.log(Outcome::Back {
                    fields: wrong.iter().map(|wrong| wrong.field.name()).collect(),
                });
            }
        })?;
        // `--save` comes after an answer that showed them.
        let already = match self.save {
            true => String::new(),
            false => checks.told.nearest(answers.note(), &form.roles).to_string(),
        };
        if let (Needed::Event(event), false) = (&form.needed, self.save) {
            let told = Told::of(event, desk.transcripts, &desk.screen)
                .map_err(|error| Refusal::new(format!("the members' transcripts do not read: {error}")))?;
            desk.log(Outcome::Shown);
            return Ok(format!("{already}{told}{AFTER_TOLD}"));
        }
        form.learned_in = desk.workplace.as_ref().map(|place| place.repository.to_string());
        let form = form.checked(desk.screen.approvals)?;
        let kept = desk.store.write(|write| {
            let notes = Notes::of(&*write)?;
            // Sent again: the first call was cut before its answer.
            if let Some(standing) = notes.same(&form, &desk.by) {
                return Ok(standing.clone());
            }
            let (standing, line) = notes.add(form, &desk.by, self.task, desk.now)?;
            write.add_lines(notes::LOG.folder, &[line], "note")?;
            Ok::<_, LedgerError>(standing)
        })?;
        let id = kept.note.id;
        desk.log(Outcome::Kept { id });
        let already = match already.is_empty() {
            true => already,
            false => format!("{already}If one does: co note end {id} --because …\n"),
        };
        let learned = desk.workplace.as_ref();
        let learned = learned.map_or_else(String::new, |place| format!("learned in {place}\n"));
        Ok(format!(
            "kept {id}\n{learned}{already}Run `co memory read {id}` in the background: it tells you what its reader says.\n"
        ))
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
    /// Whether `body` holds a credential of `approvals`: asked before anything of it is kept, in a log too.
    pub fn clean(body: &str, approvals: &Approvals) -> Result<(), Refusal> {
        match approvals.note_secret(body) {
            Some(leak) => Err(Refusal::new(format!(
                "the note holds a credential ({leak}): say where it is kept, never the value"
            ))),
            None => Ok(()),
        }
    }

    /// The form `answers` give, once every line they name stands where they say; else everything wrong with them.
    pub fn form(&self, answers: &Answers) -> Result<Form, Back> {
        let mut reading = Reading::default();
        let text = reading.part(answers.text());
        let when = reading.part(answers.when());
        let program = reading.part(answers.program());
        let harm = reading.part(answers.without());
        let said = reading.part(answers.source());
        let touches = reading.part(answers.touches().and_then(|touches| self.kept(touches)));
        let roles = reading.part(answers.roles().and_then(|roles| self.known(roles)));
        let repositories = reading.part(answers.repositories());

        let mut sought = Sought::default();
        if let Some(When::Event {
            event,
            seen: Some(line),
        }) = &when
        {
            sought.line(Asked::Seen, line, Some(event));
        }
        match &harm {
            Some(Harm::Line(Line::Quoted(line))) => sought.line(Asked::Harm, line, None),
            Some(Harm::Search(first, last)) => {
                sought.line(Asked::Harm, first, None);
                sought.line(Asked::Last, last, None);
            }
            _ => {}
        }
        if let (Some(Said::Session), Ok(quote)) = (&said, answers.quote()) {
            sought.line(Asked::Source, quote, None);
        }
        let stood = self.witness.find(&sought)?;

        let needed = when.map(|when| stood.needed(when)).and_then(|read| reading.part(read));
        let without = harm
            .map(|harm| self.without(harm, &stood))
            .and_then(|read| reading.part(read));
        let source = match said.map(|said| self.source(&said, answers, &stood)) {
            Some(Err(Untold::Refused(refusal))) => return Err(refusal.into()),
            Some(Err(Untold::Wrong(wrong))) => reading.part(Err(wrong)),
            Some(Ok(source)) => Some(source),
            None => None,
        };
        let first = text.zip(needed).zip(without).zip(source);
        let rest = program.zip(touches).zip(roles).zip(repositories);
        match first.zip(rest) {
            Some(((((text, needed), without), source), (((program, touches), roles), repositories))) => Ok(Form {
                text,
                needed,
                program,
                without,
                source,
                touches,
                roles,
                repositories,
                learned_in: None,
            }),
            None => Err(reading.0.into()),
        }
    }

    /// What happened without the note, at the lines `stood` found.
    fn without(&self, harm: Harm, stood: &Stood) -> Result<Without, Wrong> {
        match harm {
            Harm::Said(id) => self.sources.decision(id, Field::Without).map(|()| Without::Said { id }),
            Harm::Line(Line::Unshown { why }) => Ok(Without::Unshown { why }),
            Harm::Line(Line::Quoted(_)) => Ok(Without::Harm(stood.at(Asked::Harm)?.place.clone())),
            Harm::Search(..) => {
                let (first, last) = (stood.at(Asked::Harm)?, stood.at(Asked::Last)?);
                let after = last
                    .step
                    .checked_sub(first.step)
                    .ok_or_else(|| Field::Without.wrong("the last line stands before the first"))?;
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
    fn source(&self, said: &Said, answers: &Answers, stood: &Stood) -> Result<Source, Untold> {
        if !matches!(said, Said::Session) {
            return self.sources.source(said, answers.quote());
        }
        answers.quote()?;
        let found = stood.at(Asked::Source)?;
        let named = found
            .called
            .then(|| self.sources.named_in(&found.place.quote))
            .flatten();
        Ok(named.unwrap_or_else(|| Source::Session(found.place.clone())))
    }

    /// `touches`, when each memory it names is one we have. A store that did not read refuses none.
    fn kept(&self, touches: Vec<Touch>) -> Result<Vec<Touch>, Wrong> {
        let gone = touches.iter().map(|touch| touch.what).find(|what| match what {
            Known::Fact(_) => {
                let id = what.to_string();
                !self.memories.is_empty() && self.memories.iter().all(|(known, _)| *known != id)
            }
            Known::Note(_) => false,
        });
        match gone {
            Some(what) => Err(Field::Touches.wrong(format!("there is no memory {what}"))),
            None => Ok(touches),
        }
    }

    /// `roles`, when the company has each.
    fn known(&self, roles: Vec<String>) -> Result<Vec<String>, Wrong> {
        match roles.iter().find(|role| !self.roles.contains(role)) {
            Some(role) => {
                let ours = self.roles.join(", ");
                Err(Field::Roles.wrong(format!("there is no role {role:?}; ours are {ours}")))
            }
            None => Ok(roles),
        }
    }
}
