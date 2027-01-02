//! The reader of one note, in this company: its look-ups read the main checkouts, the task store and GitHub, and its
//! verdict moves the note.

use std::{
    env,
    fmt::Display,
    io::{
        self,
        Write,
    },
};

use co_core::{
    At,
    NoteId,
    Refusal,
    System,
    company::places,
};
use co_github::Gh;
use co_ledger::{
    Signature,
    notes::{
        Ending,
        Event,
        Move,
        Moving,
        Note,
        Notes,
        Source,
        State,
        Text,
        TextError,
        Topic,
    },
};
use co_reader::{
    Asked,
    EventIs,
    Judged,
    Opened,
    Reader,
    ReaderToml,
    Server,
    Verdict,
    World,
};
use co_store::store::Store;
use co_usage::JobSpend;

use crate::{
    Company,
    cmd::{
        memory::propose::KEPT,
        msg::Print,
    },
};

/// Who moves a note the reader read.
const READER: &str = "reader";
/// What opens the reason why a live note lost its event.
const FELL: &str = "Its event fell, and its `when` finds it";

/// What the reader is shown beside a note.
#[derive(Debug, Default)]
pub(crate) struct Evidence {
    /// What we have already that is nearest to the note.
    pub(crate) have: Vec<Opened>,
    /// The note's source and what shows the harm, opened, past what the reader is not shown.
    pub(crate) opened: Vec<Opened>,
    /// How often its event fired in the last week; none when nobody counted.
    pub(crate) fired: Option<u32>,
    /// Places where it fired.
    pub(crate) places: Vec<Opened>,
    /// Whether it is of a task whose texts stay with its members, so that no reader sees it.
    pub(crate) kept: bool,
    /// The message it rests on, where its writer may not open that: they hear nothing of what the reader says.
    pub(crate) unopened: Option<String>,
}

/// A note that was read and moved.
pub(crate) struct Settled {
    /// Whether it is live.
    pub(crate) is_live: bool,
    /// What the reading cost.
    pub(crate) dollars: f64,
}

/// Why a note waits still.
pub(crate) struct Unsettled {
    /// Why.
    pub(crate) why: Refusal,
    /// What kind of failure it was, where `why` may hold words of the reader's.
    pub(crate) kind: Option<String>,
    /// Whether no other note can be read for now either.
    pub(crate) stops_all: bool,
    /// What the reading cost; none where claude never said.
    pub(crate) dollars: Option<f64>,
}

impl From<Refusal> for Unsettled {
    /// What stops before any session begins costs nothing.
    fn from(why: Refusal) -> Unsettled {
        Unsettled {
            why,
            kind: None,
            stops_all: false,
            dollars: Some(0.0),
        }
    }
}

impl Unsettled {
    /// The same of a note that rests on `message`, which not everybody may open who hears why: no word of the reader's is in it.
    pub(crate) fn about(self, message: &str) -> Unsettled {
        let Some(kind) = &self.kind else {
            return self;
        };
        let why =
            format!("{kind}. The note rests on {message}, so no more is told of it");
        Unsettled {
            why: NoteReader::refused(&why),
            ..self
        }
    }
}

/// The reader for one command's company.
pub(crate) struct NoteReader<'c, 'a> {
    company: &'c Company<'a>,
    config: ReaderToml,
    runner: System,
}

impl<'c, 'a> NoteReader<'c, 'a> {
    /// The reader `build/reader.toml` sets up.
    pub(crate) fn of(company: &'c Company<'a>) -> Result<NoteReader<'c, 'a>, Refusal> {
        Ok(NoteReader {
            company,
            config: ReaderToml::of(company.build())
                .map_err(|e| NoteReader::refused(&e))?,
            runner: System::default(),
        })
    }

    fn refused(why: &dyn Display) -> Refusal {
        Refusal::new(format!("the note reader: {why}"))
    }

    fn world<'w>(&'w self, github: &'w Gh) -> Result<World<'w>, Refusal> {
        let home = self.company.home()?;
        Ok(World {
            clones: self.config.clones(home),
            store: self.company.reader()?,
            github,
            approvals: &self.company.config()?.approvals,
            closed: self.company.build().closed_tasks()?,
            places: places(),
            runner: &self.runner,
            co: home.co(),
            programs: self.config.programs(),
            env: self.company.env().clone(),
        })
    }

    /// Answers the look-ups asked on standard input, until it ends.
    pub(crate) fn serve(&self) -> Result<(), Refusal> {
        let github = self.company.owners_github()?;
        Server::new(&self.world(&github)?)
            .serve(io::stdin().lock(), io::stdout().lock())
            .map_err(|e| NoteReader::refused(&e))
    }

    /// Reads the waiting note `id` and moves it: to live, or out with the reader's reason. A reading that gave no
    /// verdict leaves it waiting.
    pub(crate) fn settle(
        &self,
        store: &Store,
        id: NoteId,
        shown: Evidence,
        out: &mut dyn Write,
    ) -> Result<Settled, Unsettled> {
        let notes = Notes::of(store).map_err(|e| NoteReader::refused(&e))?;
        let standing = notes.note(id)?;
        if standing.state != State::Waiting {
            return Err(NoteReader::refused(&format!(
                "{id} is {}, not waiting",
                standing.state
            ))
            .into());
        }
        if shown.kept {
            let refused = Move::Ended {
                why: Ending::Refused,
            };
            self.moves(store, (id, standing.event()), refused, KEPT)?;
            out.print(format_args!("{id} is turned away: {KEPT}\n"))?;
            return Ok(Settled {
                is_live: false,
                dollars: 0.0,
            });
        }
        let replaces = standing
            .note
            .form
            .replaced()
            .map(|old| Ok(&notes.note(old)?.note))
            .collect::<Result<_, Refusal>>()?;
        let github = self.company.owners_github()?;
        for repository in self.world(&github)?.fetch() {
            tracing::warn!(%repository, "the note reader: origin's default branch could not be fetched, so it is read as last fetched");
        }
        let text = standing.note.form.text.to_string();
        let event = standing.event();
        let when = standing.needed().topic();
        let asked = Asked {
            note: &standing.note,
            text: &text,
            event,
            event_is: match (event, when) {
                (None, _) => EventIs::Absent,
                (Some(_), Some(_)) => EventIs::Extra,
                (Some(_), None) => EventIs::All,
            },
            have: shown.have,
            replaces,
            opened: shown.opened,
            fired: shown.fired,
            places: shown.places,
        };
        let co = env::current_exe().map_err(|e| NoteReader::refused(&e))?;
        let reader = Reader {
            runner: &self.runner,
            program: self.company.home()?.claude(),
            config: &self.config,
            server: vec![
                co.display().to_string(),
                "memory".to_owned(),
                "look".to_owned(),
            ],
            env: self.company.env().clone(),
            folder: self.company.home()?.path().to_owned(),
        };
        let judged = reader.read(&asked);
        let spent = match &judged {
            Ok(judged) => Some(&judged.spent),
            Err(e) => e.spent(),
        };
        if let Some(tokens) = spent {
            let job = JobSpend {
                at: self.company.now(),
                model: self.config.model.clone(),
                tokens: tokens.clone(),
                searches: 0,
            };
            if let Err(error) = self.company.add_job(&job) {
                tracing::warn!(%error, "the note reader: `co usage` does not count this reading");
            }
        }
        // A start that failed before any call cost nothing; any other silence may have cost all.
        let dollars = match judged.as_ref().err() {
            Some(e) if e.never_ran() => Some(0.0),
            _ => spent.map(|tokens| tokens.usd),
        };
        let judged = judged.map_err(|e| Unsettled {
            why: NoteReader::refused(&format!("{id} stays waiting: {e}")),
            kind: Some(e.kind()),
            stops_all: e.stops_all(),
            dollars,
        })?;
        let hidden = shown.unopened.as_deref();
        let is_live = self
            .move_note(store, (&asked, when), (&judged, hidden), out)
            .map_err(|why| Unsettled {
                dollars,
                ..why.into()
            })?;
        Ok(Settled {
            is_live,
            dollars: judged.spent.usd,
        })
    }

    /// Moves the note `id`, read with `event`, `to`, as the reader. One that has another event by now waits for its own reading.
    fn moves(
        &self,
        store: &Store,
        (id, event): (NoteId, Option<&Event>),
        to: Move,
        because: &str,
    ) -> Result<(), Refusal> {
        let now = At::from(self.company.now());
        let approvals = &self.company.config()?.approvals;
        store.write(|write| {
            let notes = Notes::of(write)?;
            if notes.note(id)?.event() != event {
                return Err(NoteReader::refused(&format!(
                    "{id} got another event while it was read, so it waits: read it again"
                )));
            }
            let moving = Moving {
                to: to.clone(),
                because,
            };
            let signature = Signature {
                by: READER,
                at: now,
            };
            let (_, line) = notes.move_to(id, moving, signature, approvals)?;
            write.add_rows(&[line], "note read")?;
            Ok::<_, Refusal>(())
        })
    }

    /// Moves the note `asked` about where `judged` puts it, and says so. A live one keeps the reader's topic beside what its
    /// writer named, so a question finds it too, and one whose event fell keeps what it says of `when` it matters.
    ///
    /// The log has more readers than a message, so for a note that rests on one it holds no reason of the reader's. Its topic and
    /// a text that it put right go in where the writer may open that message, for they are told the new text and can object. Where
    /// the writer may not, `hidden`, neither goes in, and they read no word of the reader's. Whether the note is live.
    fn move_note(
        &self,
        store: &Store,
        (asked, when): (&Asked<'_, Note>, Option<&Topic>),
        (judged, hidden): (&Judged, Option<&str>),
        out: &mut dyn Write,
    ) -> Result<bool, Refusal> {
        let (id, old) = (asked.note.id, asked.text);
        let rests_on = match &asked.note.form.source {
            Source::Message { id, .. } => Some(id),
            _ => None,
        };
        let unmended;
        let verdict = match &judged.verdict {
            Verdict::Live {
                mended: Some(_), ..
            } if hidden.is_some() => {
                unmended = Verdict::Refused {
                    why: "its text is not right as it stands".to_owned(),
                    text: None,
                };
                &unmended
            }
            verdict => verdict,
        };
        let (to, because) = match verdict {
            Verdict::Live { mended, fallen } => {
                let text = mended.as_ref().map(|mended| mended.text.parse::<Text>());
                let text = text
                    .transpose()
                    .map_err(|e: TextError| NoteReader::refused(&e))?;
                let because = match mended {
                    Some(mended) => format!("text put right. {}", mended.why),
                    None => format!("read: {} look-ups bear it out", judged.looked),
                };
                let because = match fallen {
                    Some(why) => format!("{because}. {FELL}: {why}"),
                    None => because,
                };
                let given = &judged.answer.topic;
                let whole =
                    !given.topic.trim().is_empty() && !given.question.trim().is_empty();
                let found = (whole && hidden.is_none()).then(|| given.clone());
                let topic = when.filter(|_| fallen.is_some()).cloned();
                (Move::Live { topic, found, text }, because)
            }
            Verdict::Refused { why, text } => {
                let because = match text {
                    Some(text) => format!("{why} Its text put right: {text}"),
                    None => why.clone(),
                };
                (
                    Move::Ended {
                        why: Ending::Refused,
                    },
                    because,
                )
            }
        };
        let logged = rests_on.map(|message| {
            format!("read; the reason rests on {message}, which not everybody may open")
        });
        let logged = logged.as_deref().unwrap_or(&because);
        self.moves(store, (id, asked.event), to, logged)?;
        let is_live = matches!(verdict, Verdict::Live { .. });
        if let Some(message) = hidden {
            let went = if is_live { "live" } else { "turned away" };
            out.print(format_args!(
                "{id} is {went}. What its reader says rests on {message}, which you can't open.\n"
            ))?;
            return Ok(is_live);
        }
        match verdict {
            Verdict::Live { mended, fallen } => {
                let why = match mended {
                    Some(mended) => format!(", text put right. {}", mended.why),
                    None => String::new(),
                };
                out.print(format_args!("{id} is live{why}\n"))?;
                if let Some(why) = fallen {
                    out.print(format_args!("{FELL}: {why}\n"))?;
                }
                if let Some(mended) = mended {
                    out.print(format_args!(
                        "  you wrote: {old}\n  it says:   {}\nWhere that is not what you meant: co note recheck {id} \
                         --because \"…\", or co note end {id} --why wrong --because \"…\"\n",
                        mended.text
                    ))?;
                }
            }
            Verdict::Refused { .. } => {
                out.print(format_args!("{id} is turned away: {because}\n"))?
            }
        }
        let program = judged.answer.program.trim();
        if !program.is_empty() {
            out.print(format_args!("A program could take its place: {program}\n"))?;
        }
        Ok(is_live)
    }
}
