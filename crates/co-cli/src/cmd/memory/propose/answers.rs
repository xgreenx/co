//! The answers of `co memory propose`, as a member writes them: `name: answer`, one line each.

use std::{
    fmt,
    str::FromStr,
};

use co_core::{
    DecisionId,
    NoteId,
    PullRequestRef,
    Repo,
};
use co_ledger::notes::{
    AnyOf,
    Event,
    How,
    Known,
    NoForm,
    On,
    Program,
    Shown,
    Text,
    Touch,
};

/// Opens the answer of a member who can't show the line asked for.
const UNSHOWN: &str = "can't show it";
/// Says that nothing answers the question.
const NONE: [&str; 3] = ["", "no", "none"];
/// Says that a note is for every role or repository.
const ALL: &str = "all";
/// What `source` says for a line of the writer's own session.
const SESSION: &str = "session";

/// A line of the form. The questions ask for the first four; who has an exact event, or sends the lines of before, gives the
/// others.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    /// The note.
    Text,
    /// When it matters, in a sentence.
    When,
    /// What shows that it is true, or what went wrong without it.
    Proof,
    /// The roles and repositories that need it.
    For,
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
    (
        Field::When,
        "when",
        "I push a commit that changes a file under .github/workflows",
    ),
    (
        Field::Proof,
        "proof",
        "session: refusing to allow a GitHub App to create or update workflow",
    ),
    (Field::For, "for", "developer, ada/company"),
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
    (
        Field::Program,
        "program",
        "git push: refuse a branch behind its remote",
    ),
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
    /// The line as the writer wrote it, where several have its name.
    pub wrote: Option<String>,
}

/// The form's lines as written.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Answers(Vec<(Field, String)>);

/// The event that brings a note, as written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct When {
    /// The event, whose line the writer can't show or nobody looked for yet.
    pub event: Event,
    /// The line to look for.
    pub seen: Option<String>,
}

/// What one `proof` line shows.
enum Shows<'a> {
    /// What stands at a place: its words, empty where the line gives none.
    At(Said, &'a str),
    /// What the writer says, or a line whose place they left out.
    Told(&'a str),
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
    /// The writer's own sentence, which may stand in an answer of the session too.
    Told(String),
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

impl<'a> Shows<'a> {
    fn of(line: &'a str) -> Shows<'a> {
        let (place, words) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        let words = words.trim();
        if place.strip_suffix(':') == Some(SESSION) {
            return Shows::At(Said::Session, words);
        }
        match Said::named(place.trim_end_matches(':')) {
            Some(said) => Shows::At(said, words),
            None => Shows::Told(line),
        }
    }
}

impl Field {
    /// The lines that name an event.
    const EVENT: [Field; 6] = [
        Field::On,
        Field::Has,
        Field::Or,
        Field::Lacks,
        Field::Command,
        Field::Seen,
    ];

    /// Whether it is one of those that name an event.
    pub fn is_of_event(self) -> bool {
        Field::EVENT.contains(&self)
    }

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
            wrote: None,
        }
    }
}

impl fmt::Display for Wrong {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Wrong { field, why, wrote } = self;
        write!(f, "{}: {why}", field.name())?;
        if let Some(wrote) = wrote {
            write!(f, "\n  you wrote: {}: {wrote}", field.name())?;
        }
        write!(
            f,
            "\n  right would be: {}: {}",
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
        for line in form
            .lines()
            .filter(|line| !line.trim_start().starts_with("```"))
        {
            let named = line.split_once(':').and_then(|(name, answer)| {
                let (field, ..) =
                    FIELDS.iter().find(|(_, known, _)| *known == name.trim())?;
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

    /// When it matters, in the writer's words; needed unless they name an event.
    pub fn when(&self) -> Result<Option<&str>, Wrong> {
        let said = match self.names_event() {
            true => self.first(Field::When).filter(|said| !said.is_empty()),
            false => Some(self.need(Field::When)?),
        };
        // It is shown as the note's text is.
        match said.map(str::parse::<Text>) {
            Some(Err(_)) => Err(Field::When.wrong(format!(
                "one sentence of at most {} characters, without a control character",
                Text::LONGEST
            ))),
            _ => Ok(said),
        }
    }

    /// Whether a line names an event.
    fn names_event(&self) -> bool {
        Field::EVENT
            .iter()
            .any(|field| !self.each(*field).is_empty())
    }

    /// The event that brings it; none where no line names one.
    pub fn named(&self) -> Result<Option<When>, Wrong> {
        if !self.names_event() {
            return Ok(None);
        }
        let mut event = self.event()?;
        let (seen, why) = match Line::of(self.need(Field::Seen)?) {
            Line::Quoted(quote) => (Some(quote), "nobody looked for it yet".to_owned()),
            Line::Unshown { why } => (None, why),
        };
        event.seen = Shown::Unshown { why };
        Ok(Some(When { event, seen }))
    }

    /// The kind of its event.
    fn on(&self) -> Result<On, Wrong> {
        match self.first(Field::On).unwrap_or_default() {
            "answer" => Ok(On::Answer),
            "written" => Ok(On::Written),
            "created" => Ok(On::Created),
            "call" => Ok(On::Call),
            other => Err(Field::On.wrong(format!(
                "{other:?} is none of answer, written, created and call"
            ))),
        }
    }

    /// Its event, with its words.
    pub fn event(&self) -> Result<Event, Wrong> {
        let on = self.on()?;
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
        let (command, does) = said.split_once(": ").ok_or_else(|| {
            Field::Program.wrong("name the command, a colon, and what it would do")
        })?;
        Ok(Some(Program {
            command: command.trim().to_owned(),
            does: does.trim().to_owned(),
        }))
    }

    /// Refuses a `proof` line that is a path or a repository alone: sought in the session, such a name stands in any answer.
    fn proofs_have_words(&self) -> Result<(), Wrong> {
        let is_bare = |line: &&str| {
            line.contains('/')
                && !line.contains(char::is_whitespace)
                && matches!(Shows::of(line), Shows::Told(_))
        };
        match self.of(Field::Proof).find(is_bare) {
            Some(line) => Err(Field::Proof.wrong(format!(
                "{line:?} has no words that show it: copy them behind owner/repository/path, or behind `session:` where a command \
                 answered them to you"
            ))),
            None => Ok(()),
        }
    }

    /// What its `proof` lines show, in their order.
    fn proofs(&self) -> Vec<Shows<'_>> {
        self.of(Field::Proof)
            .filter(|line| !line.is_empty())
            .map(Shows::of)
            .collect()
    }

    /// What happened without it: the first line of the session that is not its source already, else what the writer says, else the
    /// source itself, where that is a step of the session, or a decision.
    pub fn without(&self) -> Result<Harm, Wrong> {
        if self.first(Field::Without).is_none() {
            return self.harm();
        }
        self.need(Field::Without)?;
        match self.each(Field::Without).as_slice() {
            [first, last] => Ok(Harm::Search(first.clone(), last.clone())),
            [line] => Ok(match line.parse() {
                Ok(id) => Harm::Said(id),
                Err(_) => Harm::Line(Line::of(line)),
            }),
            _ => Err(Field::Without
                .wrong("give the line that shows it, or a search's first and last line")),
        }
    }

    fn harm(&self) -> Result<Harm, Wrong> {
        self.proofs_have_words()?;
        let proofs = self.proofs();
        let source = self.source().ok();
        let quoted = |line: &str| Harm::Line(Line::Quoted(line.to_owned()));
        let session: Vec<&str> = proofs
            .iter()
            .filter_map(|shows| match shows {
                Shows::At(Said::Session, words) => Some(*words),
                _ => None,
            })
            .collect();
        let told: Vec<&str> = proofs
            .iter()
            .filter_map(|shows| match shows {
                Shows::Told(line) => Some(*line),
                Shows::At(..) => None,
            })
            .collect();
        let decision = proofs.iter().find_map(|shows| match shows {
            Shows::At(Said::Decision(id), _) => Some(*id),
            _ => None,
        });
        // The first of them is the source where `proof` names no other place.
        let is_source =
            self.first(Field::Source).is_none() && source == Some(Said::Session);
        let apart = session.get(usize::from(is_source)).copied();
        // Without a place the first sentence is sought as the source.
        let told = match is_source && session.is_empty() {
            true => told.get(1).or(told.first()),
            false => told.first(),
        };
        let told = told.copied();
        match (apart, told, session.first().copied(), decision) {
            (Some(words), ..) | (None, None, Some(words), _) => Ok(quoted(words)),
            (None, Some(line), ..) => Ok(match Line::of(line) {
                Line::Quoted(line) => Harm::Told(line),
                unshown @ Line::Unshown { .. } => Harm::Line(unshown),
            }),
            (None, None, None, Some(id)) => Ok(Harm::Said(id)),
            _ if proofs.is_empty() => Err(Field::Proof.wrong("it has no answer")),
            _ => Err(Field::Proof.wrong(
                "nothing says what went wrong without the note: add a second line `proof`, a sentence on it",
            )),
        }
    }

    /// The place that `proof` names: the first but for the session, else the session, where a line without a place is sought
    /// too.
    fn proved(&self) -> Result<(Said, &str), Wrong> {
        self.proofs_have_words()?;
        let (mut session, mut told) = (None, None);
        for shows in self.proofs() {
            match shows {
                Shows::At(Said::Session, words) => session = session.or(Some(words)),
                Shows::At(said, words) => return Ok((said, words)),
                Shows::Told(line) => told = told.or(Some(line)),
            }
        }
        session
            .or(told)
            .map(|words| (Said::Session, words))
            .ok_or_else(|| Field::Proof.wrong("it has no answer"))
    }

    /// Where it is said.
    pub fn source(&self) -> Result<Said, Wrong> {
        if self.first(Field::Source).is_none() {
            return self.proved().map(|(said, _)| said);
        }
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
        if self.first(Field::Source).is_some() {
            return self.need(Field::Quote);
        }
        match self.proved()? {
            (_, "") => {
                Err(Field::Quote
                    .wrong("copy the words that stand there behind the place"))
            }
            (_, words) => Ok(words),
        }
    }

    /// Whether it names the place that shows the note is true.
    pub fn names_place(&self) -> bool {
        let is_place = |shows: &Shows<'_>| matches!(shows, Shows::At(..));
        self.first(Field::Source).is_some() || self.proofs().iter().any(is_place)
    }

    /// What is wrong with `field`'s answer, because of `why`, under the line that the writer gave it in.
    pub fn wrong(&self, field: Field, why: String) -> Wrong {
        let given = self.given_in(field);
        let is_proved = matches!(field, Field::Source | Field::Quote);
        let wrote = match given == Field::Proof && is_proved {
            true => self.proving(),
            false => None,
        };
        Wrong {
            wrote: wrote.map(str::to_owned),
            ..given.wrong(why)
        }
    }

    /// The `proof` line that [`Answers::proved`] takes for the source.
    fn proving(&self) -> Option<&str> {
        let rank = |line: &&str| match Shows::of(line) {
            Shows::At(Said::Session, _) => 1,
            Shows::At(..) => 0,
            Shows::Told(_) => 2,
        };
        let lines = self.of(Field::Proof).filter(|line| !line.is_empty());
        lines.min_by_key(rank)
    }

    /// The line that the writer gave `field`'s answer in: `proof` and `for` stand for several fields.
    pub fn given_in(&self, field: Field) -> Field {
        let asked = match field {
            Field::Source | Field::Quote if self.first(Field::Source).is_none() => {
                Field::Proof
            }
            Field::Without => Field::Proof,
            Field::Roles | Field::Repositories => Field::For,
            _ => return field,
        };
        match self.first(field) {
            Some(_) => field,
            None => asked,
        }
    }

    /// What it does to the notes we have.
    pub fn touches(&self) -> Result<Vec<Touch>, Wrong> {
        self.listed(Field::Touches)
            .into_iter()
            .map(|touch| {
                let (how, what) = touch.split_once(' ').unwrap_or((touch, ""));
                let how = match how {
                    "extends" => How::Extends,
                    "replaces" => How::Replaces,
                    "repeats" => {
                        return Err(Field::Touches.wrong(
                            "a note that says the same as one we have is not kept",
                        ));
                    }
                    _ => {
                        return Err(Field::Touches
                            .wrong(format!("{touch:?} neither extends nor replaces")))
                    }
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

    /// The roles that need it; none for every role, which a form without a word of them means too.
    pub fn roles(&self) -> Vec<String> {
        match self.first(Field::Roles) {
            Some(_) => self.everyone(Field::Roles),
            None => self.named_for(|name| !name.contains('/')),
        }
    }

    /// Who `for` names, of those that `counts`.
    fn named_for(&self, counts: impl Fn(&str) -> bool) -> Vec<String> {
        let named = self.everyone(Field::For).into_iter();
        named.filter(|name| counts(name)).collect()
    }

    /// The repositories it is about; none for every one, which a form without the line means too.
    pub fn repositories(&self) -> Result<Vec<String>, Wrong> {
        let named = match self.first(Field::Repositories) {
            Some(_) => self.everyone(Field::Repositories),
            None => self.named_for(|name| name.contains('/')),
        };
        match named.iter().find(|name| name.parse::<Repo>().is_err()) {
            Some(name) => Err(Field::Repositories.wrong(format!(
                "{name:?} is no owner/repository; a comma stands between two names"
            ))),
            None => Ok(named),
        }
    }

    /// The names a field lists, or none where it says `all`.
    fn everyone(&self, field: Field) -> Vec<String> {
        let names = self.listed(field).into_iter();
        names
            .filter(|name| *name != ALL)
            .map(str::to_owned)
            .collect()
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
                (false, true, None) => {
                    return Err(
                        Field::Or.wrong(format!("no `{}` stands above it", field.name()))
                    )
                }
                (false, false, _) => {}
            }
        }
        all.into_iter()
            .map(|forms| {
                forms
                    .try_into()
                    .map_err(|error: NoForm| field.wrong(error.to_string()))
            })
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
        match opened
            .map(|_| answer[UNSHOWN.len()..].trim_start_matches([':', ',', '.', ' ']))
        {
            Some("") => Line::Unshown {
                why: "no reason given".to_owned(),
            },
            Some(why) => Line::Unshown {
                why: why.to_owned(),
            },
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
            name.strip_prefix(letter).is_some_and(|digits| {
                !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit())
            })
        };
        if numbered("D-") {
            return Some(Said::Ruling(name.to_owned()));
        }
        if numbered("M-") {
            return Some(Said::Message(name.to_owned()));
        }
        // A file's page on GitHub names its branch or commit too, and the lines it shows.
        let page = name.strip_prefix("https://github.com/").and_then(|page| {
            let (repository, file) = page.split_once("/blob/")?;
            let (_, path) = file.split_once('/')?;
            let path = path.split_once('#').map_or(path, |(path, _)| path);
            Some(format!("{repository}/{path}"))
        });
        let name = page.as_deref().unwrap_or(name);
        let lines = |tail: &str| {
            !tail.is_empty()
                && tail
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || byte == b'-')
        };
        let name = match name.rsplit_once(':') {
            Some((path, tail)) if lines(tail) => path,
            _ => name,
        };
        let mut parts = name.splitn(3, '/');
        let (owner, repository, path) = (parts.next()?, parts.next()?, parts.next()?);
        let spelt = !path.is_empty() && !path.contains(char::is_whitespace);
        let repository = format!("{owner}/{repository}")
            .parse()
            .ok()
            .filter(|_| spelt)?;
        Some(Said::File {
            repository,
            path: path.to_owned(),
        })
    }
}
