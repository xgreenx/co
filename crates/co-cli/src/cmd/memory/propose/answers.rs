//! The answers of `co memory propose`, as a member writes them: `name: answer`, one line each.

use std::fmt;
use std::str::FromStr;

use co_core::{DecisionId, NoteId, PullRequestRef, Repo};
use co_ledger::notes::{AnyOf, Event, How, Known, NoForm, NoteMoment, On, Program, Shown, Text, Topic, Touch};

/// Opens the answer of a member who can't show the line asked for.
const UNSHOWN: &str = "can't show it";
/// Says that nothing answers the question.
const NONE: [&str; 3] = ["", "no", "none"];
/// Says that a note is for every role or repository.
const ALL: &str = "all";
/// What `source` says for a line of the writer's own session.
const SESSION: &str = "session";

/// A line of the form.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    /// The note.
    Text,
    /// What happens when it is needed.
    On,
    /// Words that stand there.
    Has,
    /// Another form of the words on the line above.
    Or,
    /// Words that do not.
    Lacks,
    /// Words of the answered command.
    Command,
    /// The line where it happened.
    Seen,
    /// The topic a question stands under.
    Topic,
    /// The question.
    Question,
    /// Why no program sees the moment.
    Unseen,
    /// What a program would do.
    Program,
    /// The line that shows the harm.
    Without,
    /// Where it is said.
    Source,
    /// The words that stand there.
    Quote,
    /// What it does to what we have.
    Touches,
    /// Who needs it.
    Roles,
    /// Where.
    Repositories,
    /// The question that did not fit.
    Unclear,
}

/// Each field by the name that opens its line, with a right answer.
const FIELDS: [(Field, &str, &str); 18] = [
    (
        Field::Text,
        "text",
        "The App can't push a change to a workflow file. Commit it apart; your lead asks the manager to push it.",
    ),
    (Field::On, "on", "answer"),
    (Field::Has, "has", "refusing to allow a GitHub App"),
    (Field::Or, "or", "refusing to allow an OAuth App"),
    (Field::Lacks, "lacks", "dry run"),
    (Field::Command, "command", "git push"),
    (
        Field::Seen,
        "seen",
        "! [remote rejected] … (refusing to allow a GitHub App to create or update workflow …)",
    ),
    (Field::Topic, "topic", "GitHub Actions workflows"),
    (Field::Question, "question", "Who can push a change to a workflow file?"),
    (
        Field::Unseen,
        "unseen",
        "it is a judgement while one writes; no command, file or message shows it",
    ),
    (Field::Program, "program", "git push: refuse a branch behind its remote"),
    (
        Field::Without,
        "without",
        "! [remote rejected] … (refusing to allow a GitHub App to create or update workflow …)",
    ),
    (Field::Source, "source", "P-0001"),
    (Field::Quote, "quote", "the words, as they stand there"),
    (Field::Touches, "touches", "replaces N-0002"),
    (Field::Roles, "roles", "developer, team-lead"),
    (Field::Repositories, "repositories", "ada/company"),
    (Field::Unclear, "unclear", "question 1: two events fit"),
];

/// An answer that is plainly wrong, or missing: what is wrong with it, and a right one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wrong {
    /// The line.
    pub field: Field,
    /// What is wrong.
    pub why: String,
}

/// The form's lines as written.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Answers(Vec<(Field, String)>);

/// When a note is needed, as written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum When {
    /// At an event.
    Event {
        /// The event, whose line the writer can't show or nobody looked for yet.
        event: Event,
        /// The line to look for.
        seen: Option<String>,
    },
    /// When a member asks.
    Topic {
        /// The question it answers.
        topic: Topic,
        /// Why no program sees its moment.
        unseen: String,
    },
}

/// A line of the writer's session, as written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Line {
    /// Its words.
    Quoted(String),
    /// The writer can't show it.
    Unshown {
        /// Why.
        why: String,
    },
}

/// What happened without the note, as written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Harm {
    /// One line shows it.
    Line(Line),
    /// A search's first and last line.
    Search(String, String),
    /// The owner says so.
    Said(DecisionId),
}

/// Where the note is said, as written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Said {
    /// The owner's decision.
    Decision(DecisionId),
    /// An entry of `docs/decisions.md`.
    Ruling(String),
    /// A message.
    Message(String),
    /// A file of a repository.
    File {
        /// The repository.
        repository: Repo,
        /// The path in it.
        path: String,
    },
    /// A pull request.
    Pull(PullRequestRef),
    /// The writer's session.
    Session,
}

impl Field {
    /// The name that opens its line.
    pub fn name(self) -> &'static str {
        self.row().1
    }

    /// A right answer.
    fn example(self) -> &'static str {
        self.row().2
    }

    #[expect(clippy::expect_used, reason = "`FIELDS` has a row for each field")]
    fn row(self) -> &'static (Field, &'static str, &'static str) {
        FIELDS
            .iter()
            .find(|(field, ..)| *field == self)
            .expect("each field has its row")
    }

    /// That its answer stands nowhere in the writer's session.
    pub fn absent(self) -> Wrong {
        self.wrong("no step of your session holds these words; copy the line, with `…` for words left out")
    }

    /// That its answer is wrong, because of `why`.
    pub fn wrong(self, why: impl Into<String>) -> Wrong {
        Wrong {
            field: self,
            why: why.into(),
        }
    }
}

impl fmt::Display for Wrong {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Wrong { field, why } = self;
        write!(
            f,
            "{}: {why}\n  right would be: {}: {}",
            field.name(),
            field.name(),
            field.example()
        )
    }
}

impl From<&str> for Answers {
    /// The lines of `form`. A line that opens with no field's name goes on with the answer before it; text before the
    /// first field is the note itself.
    fn from(form: &str) -> Answers {
        let mut answers: Vec<(Field, String)> = Vec::new();
        for line in form.lines().filter(|line| !line.trim_start().starts_with("```")) {
            let named = line.split_once(':').and_then(|(name, answer)| {
                let (field, ..) = FIELDS.iter().find(|(_, known, _)| *known == name.trim())?;
                Some((*field, answer.trim().to_owned()))
            });
            match (named, answers.last_mut()) {
                (Some(named), _) => answers.push(named),
                (None, _) if line.trim().is_empty() => {}
                (None, Some((_, answer))) => {
                    if !answer.is_empty() {
                        answer.push(' ');
                    }
                    answer.push_str(line.trim());
                }
                (None, None) => answers.push((Field::Text, line.trim().to_owned())),
            }
        }
        Answers(answers)
    }
}

impl Answers {
    /// Whether the member gave the note alone.
    pub fn only_the_note(&self) -> bool {
        self.0.iter().all(|(field, _)| *field == Field::Text)
    }

    /// The note's text, whatever else stands in the form.
    pub fn note(&self) -> &str {
        self.first(Field::Text).unwrap_or_default()
    }

    /// The note's text.
    pub fn text(&self) -> Result<Text, Wrong> {
        self.note()
            .parse::<Text>()
            .map_err(|error| Field::Text.wrong(error.to_string()))
    }

    /// Why no program sees the moment of a note.
    fn unseen(&self) -> Result<&str, Wrong> {
        self.need(Field::Unseen)
    }

    /// What a member gives a note that is kept already: an event, or why there is none.
    pub fn moment(&self) -> Result<NoteMoment, Wrong> {
        if self.first(Field::Unseen).is_some() {
            let why = self.unseen()?.to_owned();
            return Ok(NoteMoment::Unseen { why });
        }
        match self.on()? {
            Some(on) => Ok(NoteMoment::Event(self.event(on)?)),
            None => Err(Field::On.wrong("the note has its topic: name an event, or say in `unseen` why there is none")),
        }
    }

    /// When it is needed. One under a topic says why no program sees its moment.
    pub fn when(&self) -> Result<When, Wrong> {
        let Some(on) = self.on()? else {
            let topic = Topic {
                topic: self.need(Field::Topic)?.to_owned(),
                question: self.need(Field::Question)?.to_owned(),
            };
            let unseen = self.unseen()?.to_owned();
            return Ok(When::Topic { topic, unseen });
        };
        let mut event = self.event(on)?;
        let (seen, why) = match Line::of(self.need(Field::Seen)?) {
            Line::Quoted(quote) => (Some(quote), "nobody looked for it yet".to_owned()),
            Line::Unshown { why } => (None, why),
        };
        event.seen = Shown::Unshown { why };
        Ok(When::Event { event, seen })
    }

    /// The kind of its event; none for a topic.
    fn on(&self) -> Result<Option<On>, Wrong> {
        Ok(Some(match self.need(Field::On)? {
            "answer" => On::Answer,
            "written" => On::Written,
            "created" => On::Created,
            "message" => On::Message,
            "call" => On::Call,
            "topic" => return Ok(None),
            other => {
                return Err(Field::On.wrong(format!(
                    "{other:?} is none of answer, written, created, message, call and topic"
                )));
            }
        }))
    }

    /// The event `on` with its words.
    fn event(&self, on: On) -> Result<Event, Wrong> {
        let has = self.either(Field::Has)?;
        if has.is_empty() {
            return Err(Field::Has.wrong("an event needs the words that stand in it"));
        }
        let command = self.either(Field::Command)?;
        if on != On::Answer && !command.is_empty() {
            return Err(Field::Command.wrong("it goes with `on: answer` alone"));
        }
        Ok(Event {
            on,
            has,
            lacks: self.each(Field::Lacks),
            command,
            seen: Shown::Unshown {
                why: "it was given to a note that was there".to_owned(),
            },
        })
    }

    /// What a program would do instead.
    pub fn program(&self) -> Result<Option<Program>, Wrong> {
        let said = self.first(Field::Program).unwrap_or_default();
        if NONE.contains(&said.to_lowercase().as_str()) {
            return Ok(None);
        }
        let (command, does) = said
            .split_once(": ")
            .ok_or_else(|| Field::Program.wrong("name the command, a colon, and what it would do"))?;
        Ok(Some(Program {
            command: command.trim().to_owned(),
            does: does.trim().to_owned(),
        }))
    }

    /// What happened without it.
    pub fn without(&self) -> Result<Harm, Wrong> {
        self.need(Field::Without)?;
        match self.each(Field::Without).as_slice() {
            [first, last] => Ok(Harm::Search(first.clone(), last.clone())),
            [line] => Ok(match line.parse() {
                Ok(id) => Harm::Said(id),
                Err(_) => Harm::Line(Line::of(line)),
            }),
            _ => Err(Field::Without.wrong("give the line that shows it, or a search's first and last line")),
        }
    }

    /// Where it is said.
    pub fn source(&self) -> Result<Said, Wrong> {
        let source = self.need(Field::Source)?;
        if source == SESSION {
            return Ok(Said::Session);
        }
        Said::named(source).ok_or_else(|| {
            Field::Source.wrong(format!(
                "{source:?} is no P-…, D-…, M-…, owner/repository/path, pull request's link or `session`"
            ))
        })
    }

    /// The words that stand at the source.
    pub fn quote(&self) -> Result<&str, Wrong> {
        self.need(Field::Quote)
    }

    /// What it does to the notes we have.
    pub fn touches(&self) -> Result<Vec<Touch>, Wrong> {
        self.need(Field::Touches)?;
        self.listed(Field::Touches)
            .into_iter()
            .map(|touch| {
                let (how, what) = touch.split_once(' ').unwrap_or((touch, ""));
                let how = match how {
                    "extends" => How::Extends,
                    "replaces" => How::Replaces,
                    "repeats" => {
                        return Err(Field::Touches.wrong("a note that says the same as one we have is not kept"));
                    }
                    _ => return Err(Field::Touches.wrong(format!("{touch:?} neither extends nor replaces"))),
                };
                let what = what
                    .trim()
                    .parse::<NoteId>()
                    .map(Known::Note)
                    .map_err(|error| Field::Touches.wrong(error.to_string()))?;
                Ok(Touch { how, what })
            })
            .collect()
    }

    /// The roles that need it; none for every role.
    pub fn roles(&self) -> Result<Vec<String>, Wrong> {
        self.everyone(Field::Roles)
    }

    /// The repositories it is about; none for every one, which a form without the line means too.
    pub fn repositories(&self) -> Result<Vec<String>, Wrong> {
        if self.first(Field::Repositories).unwrap_or_default().is_empty() {
            return Ok(Vec::new());
        }
        let named = self.everyone(Field::Repositories)?;
        let is_one = |name: &String| name.split('/').filter(|part| !part.is_empty()).count() == 2;
        match named.iter().find(|name| !is_one(name)) {
            Some(name) => Err(Field::Repositories.wrong(format!("{name:?} is no owner/repository"))),
            None => Ok(named),
        }
    }

    /// The names a field lists, or none where it says `all`.
    fn everyone(&self, field: Field) -> Result<Vec<String>, Wrong> {
        self.need(field)?;
        Ok(match self.listed(field).as_slice() {
            [ALL] => Vec::new(),
            names => names.iter().map(ToString::to_string).collect(),
        })
    }

    /// What a field lists, by commas and lines.
    fn listed(&self, field: Field) -> Vec<&str> {
        self.of(field)
            .flat_map(|answer| answer.split(','))
            .map(str::trim)
            .filter(|name| !NONE.contains(name))
            .collect()
    }

    /// Each answer of `field`, with the forms its `or` lines give it.
    fn either(&self, field: Field) -> Result<Vec<AnyOf>, Wrong> {
        let mut all: Vec<Vec<String>> = Vec::new();
        let mut under = None;
        for (named, answer) in &self.0 {
            if *named != Field::Or {
                under = Some(*named);
            }
            if answer.is_empty() {
                continue;
            }
            match (*named == field, under == Some(field), all.last_mut()) {
                (true, ..) => all.push(vec![answer.clone()]),
                (false, true, Some(forms)) => forms.push(answer.clone()),
                (false, true, None) => return Err(Field::Or.wrong(format!("no `{}` stands above it", field.name()))),
                (false, false, _) => {}
            }
        }
        all.into_iter()
            .map(|forms| forms.try_into().map_err(|error: NoForm| field.wrong(error.to_string())))
            .collect()
    }

    /// Each answer of a field that says something.
    fn each(&self, field: Field) -> Vec<String> {
        self.of(field)
            .filter(|answer| !answer.is_empty())
            .map(str::to_owned)
            .collect()
    }

    /// The first answer of a field, which it must have.
    fn need(&self, field: Field) -> Result<&str, Wrong> {
        self.first(field)
            .filter(|answer| !answer.is_empty())
            .ok_or_else(|| field.wrong("it has no answer"))
    }

    fn first(&self, field: Field) -> Option<&str> {
        self.of(field).next()
    }

    fn of(&self, field: Field) -> impl Iterator<Item = &str> {
        self.0
            .iter()
            .filter(move |(named, _)| *named == field)
            .map(|(_, answer)| answer.as_str())
    }
}

impl Line {
    fn of(answer: &str) -> Line {
        let answer = &answer.replace('’', "'");
        let opened = answer
            .get(..UNSHOWN.len())
            .filter(|said| said.eq_ignore_ascii_case(UNSHOWN));
        match opened.map(|_| answer[UNSHOWN.len()..].trim_start_matches([':', ',', '.', ' '])) {
            Some("") => Line::Unshown {
                why: "no reason given".to_owned(),
            },
            Some(why) => Line::Unshown { why: why.to_owned() },
            None => Line::Quoted(answer.to_owned()),
        }
    }
}

impl Said {
    /// The place `name` names; none for a text that names none.
    pub fn named(name: &str) -> Option<Said> {
        if let Ok(id) = name.parse() {
            return Some(Said::Decision(id));
        }
        if let Ok(link) = PullRequestRef::from_str(name) {
            return Some(Said::Pull(link));
        }
        let numbered = |letter: &str| {
            name.strip_prefix(letter)
                .is_some_and(|digits| !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit()))
        };
        if numbered("D-") {
            return Some(Said::Ruling(name.to_owned()));
        }
        if numbered("M-") {
            return Some(Said::Message(name.to_owned()));
        }
        let mut parts = name.splitn(3, '/');
        let (owner, repository, path) = (parts.next()?, parts.next()?, parts.next()?);
        let spelt = !path.is_empty() && !path.contains(char::is_whitespace);
        let repository = format!("{owner}/{repository}").parse().ok().filter(|_| spelt)?;
        Some(Said::File {
            repository,
            path: path.to_owned(),
        })
    }
}
