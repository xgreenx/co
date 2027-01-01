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
        Move,
        Moving,
        Note,
        Notes,
        State,
        Text,
        TextError,
    },
};
use co_reader::{
    Asked,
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
    cmd::msg::Print,
};

/// Who moves a note the reader read.
const READER: &str = "reader";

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
    ) -> Result<(), Refusal> {
        let notes = Notes::of(store).map_err(|e| NoteReader::refused(&e))?;
        let standing = notes.note(id)?;
        if standing.state != State::Waiting {
            return Err(NoteReader::refused(&format!(
                "{id} is {}, not waiting",
                standing.state
            )));
        }
        if standing.event().is_none() {
            return Err(NoteReader::refused(&format!(
                "no event brings {id}, so only a question would find it: give it one with `co note moment {id}`"
            )));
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
        let asked = Asked {
            note: &standing.note,
            text: &text,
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
        let judged = judged
            .map_err(|e| NoteReader::refused(&format!("{id} stays waiting: {e}")))?;
        self.move_note(store, &asked, &judged, out)
    }

    /// Moves the note `asked` about where `judged` puts it, and says so. A live one keeps the reader's topic beside its
    /// event, so a question finds it too.
    fn move_note(
        &self,
        store: &Store,
        asked: &Asked<'_, Note>,
        judged: &Judged,
        out: &mut dyn Write,
    ) -> Result<(), Refusal> {
        let (id, old) = (asked.note.id, asked.text);
        let (to, because) = match &judged.verdict {
            Verdict::Live { mended } => {
                let text = mended.as_ref().map(|mended| mended.text.parse::<Text>());
                let text = text
                    .transpose()
                    .map_err(|e: TextError| NoteReader::refused(&e))?;
                let because = match mended {
                    Some(mended) => format!("text put right. {}", mended.why),
                    None => format!("read: {} look-ups bear it out", judged.looked),
                };
                let given = &judged.answer.topic;
                let whole =
                    !given.topic.trim().is_empty() && !given.question.trim().is_empty();
                let found = whole.then(|| given.clone());
                let topic = None;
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
        let now = At::from(self.company.now());
        let approvals = &self.company.config()?.approvals;
        store.write(|write| {
            let notes = Notes::of(write)?;
            let moving = Moving {
                to: to.clone(),
                because: &because,
            };
            let signature = Signature {
                by: READER,
                at: now,
            };
            let (_, line) = notes.move_to(id, moving, signature, approvals)?;
            write.add_rows(&[line], "note read")?;
            Ok::<_, Refusal>(())
        })?;
        match &judged.verdict {
            Verdict::Live { mended } => {
                let why = match mended.is_some() {
                    true => format!(", {because}"),
                    false => String::new(),
                };
                out.print(format_args!("{id} is live{why}\n"))?;
                if let Some(mended) = mended {
                    out.print(format_args!(
                        "  you wrote: {old}\n  it says:   {}\nWhere that is not what you meant: co note recheck {id} \
                         --because \"…\", or co note end {id} --why wrong --because \"…\"\n",
                        mended.text
                    ))?;
                }
                self.company.note_tasks(store, out);
            }
            Verdict::Refused { .. } => {
                out.print(format_args!("{id} is turned away: {because}\n"))?
            }
        }
        let program = judged.answer.program.trim();
        if !program.is_empty() {
            out.print(format_args!("A program could take its place: {program}\n"))?;
        }
        Ok(())
    }
}
