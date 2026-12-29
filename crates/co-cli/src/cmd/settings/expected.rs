//! `build/expected.toml`: what a company's own settings and texts must answer. `co settings check` asks each line. A
//! line gives one or more cases of a kind, and in `why` what they hold.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::{
    Changed,
    GateName,
    Group,
    Repo,
    Ruling,
    Work,
};
use co_roles::roles::{
    Role,
    Templates,
};
use regex::Regex;
use serde::Deserialize;

use super::checkout::{
    Checkout,
    HOME,
    Tables as _,
};
use crate::cmd::hook::{
    call::{
        ToolCall,
        ToolInput,
        ToolResponse,
    },
    closed::Refused,
};

/// The file, in `build/`.
pub(crate) const FILE: &str = "expected.toml";

/// The lines of each kind. A kind that is missing, empty or unknown is refused, so nobody empties the file unseen; only
/// `size` and `same` may be missing, for a company without short texts.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Expected {
    /// The tables of `build/` that a program of the company's own reads, each with that program's file.
    #[serde(default, rename = "read-by")]
    pub(crate) read_by: BTreeMap<String, String>,
    /// The texts that tell a member which `co` command to run, each a markdown file or a folder of them, below the
    /// checkout.
    #[serde(default)]
    pub(crate) texts: Vec<String>,
    text: Lines<TextLine>,
    trigger: Lines<TriggerLine>,
    closed: Lines<ClosedLine>,
    credential: Lines<CredentialLine>,
    groups: Lines<GroupsLine>,
    merge: Lines<MergeLine>,
    limits: Lines<LimitsLine>,
    name: Lines<NameLine>,
    /// Without one no length is asked.
    size: Option<Lines<SizeLine>>,
    /// Without one no two texts are compared.
    same: Option<Lines<SameLine>>,
}

/// The lines of one kind, or the cases of a line: one at least, or nothing would be asked.
#[derive(Debug, Deserialize)]
#[serde(try_from = "Vec<T>", bound = "T: Deserialize<'de>")]
struct Lines<T>(Vec<T>);

impl<T> TryFrom<Vec<T>> for Lines<T> {
    type Error = &'static str;

    fn try_from(lines: Vec<T>) -> Result<Self, Self::Error> {
        match lines.is_empty() {
            true => Err(
                "an empty list asks nothing: a kind has a line at least, and a line a case",
            ),
            false => Ok(Lines(lines)),
        }
    }
}

/// `[[text]]`: phrases that stand in a brief or a file, and those that don't.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TextLine {
    why: String,
    of: Texts,
    /// Only what stands from the first of these up to the second.
    between: Option<[String; 2]>,
    /// Each stands there, one behind the other.
    #[serde(default)]
    has: Vec<String>,
    /// None stands there.
    #[serde(default)]
    lacks: Vec<String>,
    /// No line there has what one of these patterns finds.
    #[serde(default, rename = "lacks-like")]
    lacks_like: Vec<String>,
}

/// The texts of a `[[text]]`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Texts {
    /// The brief of each of these roles for `dev-api`, who reports to `lead-9`; the manager is `local_abc`.
    Brief(Lines<String>),
    /// That of every role that has one of the common kind.
    EveryBrief,
    /// The brief of each of these roles for a review of `{pr}` as `review-5`.
    Review(Lines<String>),
    /// These files of the checkout.
    File(Lines<String>),
    /// Every `.toml` of `build/` but these.
    TablesBut(BTreeSet<String>),
}

/// `[[trigger]]`: a call and the rules of `triggers.toml` that it fires, no others.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TriggerLine {
    why: String,
    /// The tool called; without it the shell.
    tool: Option<String>,
    /// The commands of a shell, or the files of another tool; each is a case.
    given: Option<Lines<String>>,
    /// What the call printed; each is a case.
    printed: Option<Lines<String>>,
    /// What the conversation read of a call that failed; each is a case, and the line names nothing else of the call.
    failed: Option<Lines<String>>,
    /// Whose rules are asked; without it all of them.
    role: Option<String>,
    /// The rules in their order; none for a call that fires none.
    fires: Vec<String>,
    /// How the path of the file ends that the first rule brings.
    file: Option<String>,
}

/// `[[closed]]`: shell lines that a `Read` rule of `.claude/settings.json` refuses, or that run.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ClosedLine {
    why: String,
    lines: Lines<String>,
    /// The folder they are typed in; without it the checkout.
    folder: Option<String>,
    gives: Gate,
}

/// What becomes of a shell line.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Gate {
    /// It runs.
    Runs,
    /// A rule that holds one of these words refuses it.
    RefusedBy(Vec<String>),
}

/// `[[credential]]`: texts that `approvals.toml` takes for a secret, or lets pass.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CredentialLine {
    why: String,
    /// `{36}` stands for that many letters and digits, `{hex:64}` for hexadecimal ones: no search takes the line itself
    /// for a secret.
    texts: Lines<String>,
    r#in: Kept,
    secret: bool,
}

/// Where a text would be kept.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Kept {
    Note,
    Message,
}

/// `[[groups]]`: whose approve a change of each of these files needs.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct GroupsLine {
    why: String,
    repository: Repo,
    files: Lines<String>,
    /// The groups in their order; one role of each approves.
    needs: Vec<Group>,
}

/// `[[merge]]`: who merges a change of each of these files.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct MergeLine {
    why: String,
    repositories: Lines<Repo>,
    files: Lines<String>,
    /// The one line that the change adds.
    #[serde(default = "MergeLine::line")]
    line: String,
    /// The approve it has beside the usual ones.
    approve: Option<Approve>,
    gives: Merger,
}

/// An approve with the check it carries.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Approve {
    role: String,
    check: String,
}

/// Whose a merge is.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Merger {
    /// The company's.
    Company,
    /// A person's, a manager's or the owner's.
    Person,
    /// A manager's, who judges whether it needs the owner.
    Manager,
    /// The owner's.
    Owner,
    /// Its line merges by itself.
    ByItself,
    /// Its line waits for a person's look, for a reason that holds these words.
    ByHand(String),
    /// This job, when it is red after the merge, keeps the next ones back.
    KeptBy(String),
}

/// `[[limits]]`: what a member takes, or is kept from by `limits.toml`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct LimitsLine {
    why: String,
    members: Lines<String>,
    /// Each is a case.
    work: Lines<Piece>,
    gives: Taken,
}

/// A piece of work.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Piece {
    /// A message with this text.
    Message(String),
    /// A plan row in these repositories.
    Row(Vec<Repo>),
    /// Any at all: whether the member is off.
    Any,
}

/// What becomes of it.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Taken {
    /// The member takes it.
    Taken,
    /// It is passed over, in words that hold these.
    Over(String),
}

/// `[[name]]`: texts that the search before a public push holds back by our own words, or lets out.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct NameLine {
    why: String,
    texts: Lines<String>,
    held: bool,
}

/// `[[size]]`: how long texts may be.
#[derive(Debug, Deserialize)]
#[serde(try_from = "SizeRow")]
struct SizeLine {
    why: String,
    of: Measured,
    most: Most,
}

/// A `[[size]]` as it is written.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SizeRow {
    why: String,
    of: Measured,
    together: Option<usize>,
    each: Option<Each>,
}

/// The texts that a `[[size]]` measures.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Measured {
    /// These files of the checkout.
    File(Lines<String>),
    /// The documents that the agent files' templates name.
    NamedByTemplates,
}

/// The most bytes that a `[[size]]` allows.
#[derive(Debug)]
enum Most {
    /// All its texts together.
    Together(usize),
    /// Each part that a pattern finds in one of them.
    Each(Each),
}

/// `each` of a `[[size]]`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Each {
    like: Parts,
    most: usize,
}

impl TryFrom<SizeRow> for SizeLine {
    type Error = &'static str;

    fn try_from(row: SizeRow) -> Result<Self, Self::Error> {
        let SizeRow {
            why,
            of,
            together,
            each,
        } = row;
        let most = match (together, each) {
            (Some(most), None) => Most::Together(most),
            (None, Some(each)) => Most::Each(each),
            _ => {
                return Err(
                    "a size has either `together`, the most bytes of its texts, or `each`, the most of a part",
                );
            }
        };
        Ok(SizeLine { why, of, most })
    }
}

/// `[[same]]`: a short text that has each part of a long one, in its order.
#[derive(Debug, Deserialize)]
#[serde(try_from = "SameRow")]
struct SameLine {
    why: String,
    long: Listed,
    short: Listed,
}

/// A `[[same]]` as it is written.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SameRow {
    why: String,
    long: Listed,
    short: Listed,
}

/// A text of the checkout and the parts it lists.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Listed {
    file: String,
    like: Parts,
}

impl TryFrom<SameRow> for SameLine {
    type Error = &'static str;

    fn try_from(row: SameRow) -> Result<Self, Self::Error> {
        let SameRow { why, long, short } = row;
        if long.like.groups() != short.like.groups() {
            return Err(
                "the patterns of `long` and `short` have as many groups, since these are compared",
            );
        }
        Ok(SameLine { why, long, short })
    }
}

/// A pattern that finds the parts of a text, each named by what its groups hold.
#[derive(Debug, Deserialize)]
#[serde(try_from = "String")]
struct Parts(Regex);

/// Why a pattern names no parts.
#[derive(Debug, thiserror::Error)]
enum NoParts {
    /// It is no pattern.
    #[error(transparent)]
    Unread(#[from] regex::Error),
    /// Nothing would tell one part from another.
    #[error("{0:?} has no group, `(…)`, that names what it finds")]
    Unnamed(String),
}

impl TryFrom<String> for Parts {
    type Error = NoParts;

    fn try_from(pattern: String) -> Result<Self, Self::Error> {
        let parts = Parts(Regex::new(&pattern)?);
        match parts.groups() {
            0 => Err(NoParts::Unnamed(pattern)),
            _ => Ok(parts),
        }
    }
}

/// A part of a text.
struct Part<'t> {
    /// What the groups of its pattern hold.
    name: String,
    /// All that the pattern found.
    text: &'t str,
}

impl Parts {
    /// How many groups its pattern has.
    fn groups(&self) -> usize {
        self.0.captures_len() - 1
    }

    /// Each part of `text`, the file `file`, in its order; none at all is a fault.
    fn of<'t>(&self, file: &str, text: &'t str) -> Result<Vec<Part<'t>>, String> {
        let found = self.0.captures_iter(text).map(|found| {
            let text = found.get(0).map_or("", |all| all.as_str());
            let named = found.iter().skip(1).flatten().map(|group| group.as_str());
            let name = named.collect::<Vec<_>>().join(" ");
            Part { name, text }
        });
        let parts: Vec<Part<'t>> = found.collect();
        match parts.is_empty() {
            true => Err(format!("nothing in {file} is like {:?}", self.0.as_str())),
            false => Ok(parts),
        }
    }
}

/// What is wrong with one line.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Unmet {
    kind: &'static str,
    why: String,
    said: String,
}

impl fmt::Display for Unmet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Unmet { kind, why, said } = self;
        write!(f, "build/{FILE}: {kind}, \"{why}\": {said}")
    }
}

/// A kind of line.
trait Asked {
    /// Its name in the file.
    const KIND: &'static str;

    fn why(&self) -> &str;

    /// Every case of it that `checkout` answers otherwise; an error for a line that can't be asked.
    fn unmet(&self, checkout: &Checkout) -> Result<Vec<String>, String>;
}

impl Expected {
    /// Each member a `[[limits]]` line names, once.
    pub(crate) fn members(&self) -> BTreeSet<&str> {
        let lines = self.limits.0.iter();
        lines
            .flat_map(|line| line.members.0.iter().map(String::as_str))
            .collect()
    }

    /// The kinds that may be missing and are, each with what nobody asks then.
    pub(crate) fn unasked(&self) -> impl Iterator<Item = (&'static str, &'static str)> {
        let size = (SizeLine::KIND, "how long a text is");
        let same = (
            SameLine::KIND,
            "whether a short text has what a long one has",
        );
        [
            self.size.is_none().then_some(size),
            self.same.is_none().then_some(same),
        ]
        .into_iter()
        .flatten()
    }

    /// The files and folders of the checkout that its lines name, but for the tables of `build/`.
    pub(crate) fn places(&self) -> impl Iterator<Item = &str> {
        let texts = self.text.0.iter().filter_map(|line| match &line.of {
            Texts::File(files) => Some(&files.0),
            Texts::Brief(_) | Texts::EveryBrief | Texts::Review(_) => None,
            Texts::TablesBut(_) => None,
        });
        let sizes = self.size.iter().flat_map(|lines| &lines.0);
        let sizes = sizes.filter_map(|line| match &line.of {
            Measured::File(files) => Some(&files.0),
            Measured::NamedByTemplates => None,
        });
        let same = self.same.iter().flat_map(|lines| &lines.0);
        let same = same.flat_map(|line| [&line.long.file, &line.short.file]);
        let files = texts.chain(sizes).flatten().chain(same);
        self.texts.iter().chain(files).map(String::as_str)
    }

    /// Every line that `checkout` answers otherwise.
    pub(crate) fn unmet(&self, checkout: &Checkout) -> Vec<Unmet> {
        let mut unmet = Vec::new();
        self.text.ask(checkout, &mut unmet);
        self.trigger.ask(checkout, &mut unmet);
        self.closed.ask(checkout, &mut unmet);
        self.credential.ask(checkout, &mut unmet);
        self.groups.ask(checkout, &mut unmet);
        self.merge.ask(checkout, &mut unmet);
        self.limits.ask(checkout, &mut unmet);
        self.name.ask(checkout, &mut unmet);
        if let Some(size) = &self.size {
            size.ask(checkout, &mut unmet);
        }
        if let Some(same) = &self.same {
            same.ask(checkout, &mut unmet);
        }
        unmet
    }
}

impl<T: Asked> Lines<T> {
    fn ask(&self, checkout: &Checkout, unmet: &mut Vec<Unmet>) {
        for line in &self.0 {
            let said = line.unmet(checkout).unwrap_or_else(|why| vec![why]);
            unmet.extend(said.into_iter().map(|said| Unmet {
                kind: T::KIND,
                why: line.why().to_owned(),
                said,
            }));
        }
    }
}

impl TextLine {
    /// Each text with its name and the role `{role}` stands for.
    fn texts(
        &self,
        checkout: &Checkout,
    ) -> Result<Vec<(String, String, String)>, String> {
        let catalog = &checkout.catalog;
        let role = |key: &String| catalog.role(key).map_err(|e| e.to_string());
        let brief = |role: &Role| {
            Ok((
                format!("the brief of {}", role.key),
                checkout.brief(role)?,
                role.key.clone(),
            ))
        };
        let review = |role: &Role| {
            let text = checkout.review(role)?;
            Ok((
                format!("the review brief of {}", role.key),
                text,
                role.key.clone(),
            ))
        };
        match &self.of {
            Texts::Brief(roles) => roles.0.iter().map(|key| brief(role(key)?)).collect(),
            Texts::EveryBrief => catalog
                .roles
                .values()
                .filter(|role| role.brief.is_empty())
                .map(brief)
                .collect(),
            Texts::Review(roles) => {
                roles.0.iter().map(|key| review(role(key)?)).collect()
            }
            Texts::File(files) => files
                .0
                .iter()
                .map(|file| Ok((file.clone(), checkout.file(file)?, String::new())))
                .collect(),
            Texts::TablesBut(names) => {
                let folder = checkout.build.path();
                let tables = folder
                    .tables()
                    .map_err(|e| format!("{}: {e}", folder.display()))?;
                if let Some(gone) = names.difference(&tables).next() {
                    return Err(format!("build/ has no {gone}"));
                }
                let asked = tables.difference(names).map(|table| {
                    let file = format!("build/{table}");
                    let text = checkout.file(&file)?;
                    Ok((file, text, String::new()))
                });
                asked.collect()
            }
        }
    }
}

impl Asked for TextLine {
    const KIND: &'static str = "text";

    fn why(&self) -> &str {
        &self.why
    }

    fn unmet(&self, checkout: &Checkout) -> Result<Vec<String>, String> {
        if self.has.is_empty() && self.lacks.is_empty() && self.lacks_like.is_empty() {
            return Err("it names no phrase".to_owned());
        }
        let mut phrases = self
            .has
            .iter()
            .chain(&self.lacks)
            .chain(&self.lacks_like)
            .chain(self.between.iter().flatten());
        if phrases.any(String::is_empty) {
            return Err("an empty phrase asks nothing".to_owned());
        }
        let patterns = self.lacks_like.iter().map(|pattern| Regex::new(pattern));
        let patterns: Vec<Regex> = patterns
            .collect::<Result<_, _>>()
            .map_err(|e| e.to_string())?;
        let mut unmet = Vec::new();
        for (name, text, role) in self.texts(checkout)? {
            let mut part = text.as_str();
            let mut above = 0;
            if let Some([from, to]) = &self.between {
                let start = part
                    .find(from)
                    .ok_or_else(|| format!("{name} has no {from:?}"))?;
                above = part[..start].matches('\n').count();
                part = &part[start..];
                let end = part[from.len()..]
                    .find(to)
                    .ok_or_else(|| format!("{name} has no {to:?} behind {from:?}"))?;
                part = &part[..from.len() + end];
            }
            let mut rest = part;
            for phrase in &self.has {
                let phrase = checkout.filled(phrase, &role)?;
                match rest.find(&phrase) {
                    Some(at) => rest = &rest[at + phrase.len()..],
                    None if part.contains(&phrase) => unmet
                        .push(format!("{name} has {phrase:?} before the one above it")),
                    None => unmet.push(format!("{name} has no {phrase:?}")),
                }
            }
            for phrase in &self.lacks {
                let phrase = checkout.filled(phrase, &role)?;
                if part.contains(&phrase) {
                    unmet.push(format!("{name} has {phrase:?}"));
                }
            }
            for (at, line) in part.lines().enumerate() {
                let found = patterns.iter().flat_map(|pattern| pattern.find_iter(line));
                unmet.extend(found.map(|found| {
                    format!("{name}:{}: has {:?}", above + at + 1, found.as_str())
                }));
            }
        }
        Ok(unmet)
    }
}

impl Asked for SizeLine {
    const KIND: &'static str = "size";

    fn why(&self) -> &str {
        &self.why
    }

    fn unmet(&self, checkout: &Checkout) -> Result<Vec<String>, String> {
        let named;
        let files: Vec<&String> = match &self.of {
            Measured::File(files) => files.0.iter().collect(),
            Measured::NamedByTemplates => {
                named = Templates::of(&checkout.build).documents();
                named.iter().collect()
            }
        };
        let texts = files
            .into_iter()
            .map(|file| Ok((file, checkout.file(file)?)));
        let texts: Vec<(&String, String)> = texts.collect::<Result<_, String>>()?;
        let mut unmet = Vec::new();
        match &self.most {
            Most::Together(most) => {
                let size: usize = texts.iter().map(|(_, text)| text.len()).sum();
                if size > *most {
                    let files: Vec<&str> =
                        texts.iter().map(|(file, _)| file.as_str()).collect();
                    let files = files.join(", ");
                    unmet.push(format!(
                        "{files}: {size} bytes together, {most} at the most"
                    ));
                }
            }
            Most::Each(Each { like, most }) => {
                for (file, text) in &texts {
                    let parts = like.of(file, text)?;
                    let long = parts.iter().filter(|part| part.text.len() > *most);
                    unmet.extend(long.map(|Part { name, text }| {
                        format!(
                            "{file}: {name} has {} bytes, {most} at the most",
                            text.len()
                        )
                    }));
                }
            }
        }
        Ok(unmet)
    }
}

impl Asked for SameLine {
    const KIND: &'static str = "same";

    fn why(&self) -> &str {
        &self.why
    }

    fn unmet(&self, checkout: &Checkout) -> Result<Vec<String>, String> {
        let names = |Listed { file, like }: &Listed| {
            let text = checkout.file(file)?;
            let parts = like.of(file, &text)?.into_iter();
            Ok::<Vec<String>, String>(parts.map(|part| part.name).collect())
        };
        let (long, short) = (names(&self.long)?, names(&self.short)?);
        if long == short {
            return Ok(Vec::new());
        }
        let odd = long
            .iter()
            .filter(|one| !short.contains(one))
            .chain(short.iter().filter(|one| !long.contains(one)));
        let odd: Vec<&str> = odd.map(String::as_str).collect();
        let what = match odd.is_empty() {
            true => "the order, or one twice".to_owned(),
            false => odd.join(", "),
        };
        Ok(vec![format!(
            "{}: it differs from {} in {what}",
            self.short.file, self.long.file
        )])
    }
}

impl TriggerLine {
    /// Each call of it, with the words that name it.
    fn calls(&self) -> Result<Vec<(String, ToolCall)>, String> {
        let named = self.tool.is_some() || self.given.is_some() || self.printed.is_some();
        if let Some(failed) = &self.failed {
            if named {
                return Err(
                    "`failed` stands without `tool`, `given` and `printed`".to_owned()
                );
            }
            let failed = failed.0.iter().map(|error| {
                let call = ToolCall {
                    error: Some(error.clone()),
                    ..ToolCall::default()
                };
                (format!("a call that failed with {error:?}"), call)
            });
            return Ok(failed.collect());
        }
        if self.given.is_none() && self.printed.is_none() {
            return Err("it names no call".to_owned());
        }
        let tool = self.tool.as_deref().unwrap_or("Bash");
        let call = |given: &str, printed: &str| {
            let input = match tool {
                "Bash" => ToolInput {
                    command: Some(given.to_owned()),
                    ..ToolInput::default()
                },
                _ => ToolInput {
                    file_path: Some(given.to_owned()),
                    ..ToolInput::default()
                },
            };
            ToolCall {
                tool_name: tool.to_owned(),
                tool_input: input,
                tool_response: Some(ToolResponse {
                    stdout: Some(printed.to_owned()),
                    ..ToolResponse::default()
                }),
                error: None,
            }
        };
        let nothing = [String::new()];
        let each = |cases: &Option<Lines<String>>| {
            cases
                .as_ref()
                .map_or(&nothing[..], |cases| &cases.0)
                .to_vec()
        };
        let mut calls = Vec::new();
        for given in each(&self.given) {
            for printed in each(&self.printed) {
                calls.push((
                    format!("{tool} {given:?} that printed {printed:?}"),
                    call(&given, &printed),
                ));
            }
        }
        Ok(calls)
    }
}

impl Asked for TriggerLine {
    const KIND: &'static str = "trigger";

    fn why(&self) -> &str {
        &self.why
    }

    fn unmet(&self, checkout: &Checkout) -> Result<Vec<String>, String> {
        let table = &checkout.table;
        if let Some(rule) = self.fires.iter().find(|rule| table.named(rule).is_none()) {
            return Err(format!("triggers.toml has no rule {rule}"));
        }
        if let Some(role) = &self.role {
            checkout.catalog.role(role).map_err(|e| e.to_string())?;
        }
        let role = self.role.as_deref();
        let read = |rule: &str| {
            role.is_none() || table.named(rule).is_some_and(|rule| rule.is_for(role))
        };
        let mut unmet = Vec::new();
        for (name, call) in self.calls()? {
            let said: Vec<_> = table
                .said_on(&call, Path::new("/no/such/disk"))
                .filter(|said| read(said.rule))
                .collect();
            let fired: Vec<&str> = said.iter().map(|said| said.rule).collect();
            if fired != self.fires {
                unmet.push(format!(
                    "{name} fires {}, not {}",
                    listed(&fired),
                    listed(&self.fires)
                ));
            }
            if let Some(end) = &self.file {
                let file = said.first().and_then(|said| said.file.as_ref());
                if !file.is_some_and(|file| file.ends_with(end)) {
                    unmet.push(format!("{name} brings no file that ends in {end}"));
                }
            }
        }
        Ok(unmet)
    }
}

/// `names` on one line, or that there are none.
fn listed<T: AsRef<str>>(names: &[T]) -> String {
    match names.is_empty() {
        true => "nothing".to_owned(),
        false => names
            .iter()
            .map(AsRef::as_ref)
            .collect::<Vec<_>>()
            .join(", "),
    }
}

impl Asked for ClosedLine {
    const KIND: &'static str = "closed";

    fn why(&self) -> &str {
        &self.why
    }

    fn unmet(&self, checkout: &Checkout) -> Result<Vec<String>, String> {
        let folder = match &self.folder {
            Some(folder) => PathBuf::from(checkout.filled(folder, "")?),
            None => checkout.root.clone(),
        };
        let mut unmet = Vec::new();
        for line in &self.lines.0 {
            let refused = checkout.closed.refused(line, &folder, Path::new(HOME));
            let said = match (&self.gives, &refused) {
                (Gate::Runs, None) => continue,
                (Gate::RefusedBy(words), Some(Refused::Names(named)))
                    if words.iter().any(|word| named.rule.contains(word)) =>
                {
                    continue;
                }
                (_, None) => "it runs".to_owned(),
                (_, Some(Refused::Names(named))) => format!("{} refuses it", named.rule),
                (_, Some(_)) => "it is refused, and by no rule".to_owned(),
            };
            unmet.push(format!("{line:?}: {said}"));
        }
        Ok(unmet)
    }
}

impl Asked for CredentialLine {
    const KIND: &'static str = "credential";

    fn why(&self) -> &str {
        &self.why
    }

    fn unmet(&self, checkout: &Checkout) -> Result<Vec<String>, String> {
        let approvals = &checkout.config.approvals;
        let mut unmet = Vec::new();
        for line in &self.texts.0 {
            let text = checkout.filled(line, "")?;
            let found = match self.r#in {
                Kept::Note => approvals.note_secret(&text),
                Kept::Message => approvals.secret(&text),
            };
            if found.is_some() != self.secret {
                let said = if self.secret {
                    "it passes"
                } else {
                    "it counts as a secret"
                };
                unmet.push(format!("{line:?}: {said}"));
            }
        }
        Ok(unmet)
    }
}

impl Asked for GroupsLine {
    const KIND: &'static str = "groups";

    fn why(&self) -> &str {
        &self.why
    }

    fn unmet(&self, checkout: &Checkout) -> Result<Vec<String>, String> {
        let said = |groups: &[Group]| {
            listed(
                &groups
                    .iter()
                    .map(|group| group.join(" or "))
                    .collect::<Vec<_>>(),
            )
        };
        let mut unmet = Vec::new();
        for file in &self.files.0 {
            let one = [file.clone()];
            let needs =
                checkout
                    .config
                    .required(&self.repository, &one, GateName::Merge, &[]);
            if needs != self.needs {
                unmet.push(format!(
                    "{file} needs {}, not {}",
                    said(&needs),
                    said(&self.needs)
                ));
            }
        }
        Ok(unmet)
    }
}

impl MergeLine {
    fn line() -> String {
        "a line".to_owned()
    }
}

impl Asked for MergeLine {
    const KIND: &'static str = "merge";

    fn why(&self) -> &str {
        &self.why
    }

    fn unmet(&self, checkout: &Checkout) -> Result<Vec<String>, String> {
        let merge = &checkout.config.approvals.merge;
        let line = checkout.filled(&self.line, "")?;
        let given = |role: &str, check: &str| {
            let approve = self.approve.as_ref();
            approve.is_some_and(|approve| approve.role == role && approve.check == check)
        };
        let mut unmet = Vec::new();
        if let Some(approve) = self
            .approve
            .as_ref()
            .filter(|approve| !checkout.catalog.roles.contains_key(&approve.role))
        {
            unmet.push(format!(
                "`approve` names {}, no role of build/roles.toml",
                approve.role
            ));
        }
        for repo in &self.repositories.0 {
            for file in &self.files.0 {
                let changed = [Changed {
                    path: file,
                    previous: None,
                    lines: Some(vec![&line]),
                }];
                let by_hand =
                    || merge.by_hand(repo, &changed, []).map(|why| why.to_string());
                let ruling = || merge.ruling(repo, &changed, given);
                let said = match &self.gives {
                    gives @ (Merger::Company
                    | Merger::Person
                    | Merger::Manager
                    | Merger::Owner) => match (gives, ruling()) {
                        (Merger::Company, Ruling::Company)
                        | (Merger::Person, Ruling::Manager(_) | Ruling::Owner(_))
                        | (Merger::Manager, Ruling::Manager(_))
                        | (Merger::Owner, Ruling::Owner(_)) => continue,
                        (_, Ruling::Company) => "the company's to merge".to_owned(),
                        (_, Ruling::Manager(_)) => "a manager's to judge".to_owned(),
                        (_, Ruling::Owner(_)) => "the owner's to merge".to_owned(),
                    },
                    Merger::ByItself => match by_hand() {
                        Some(why) => format!("by hand, since it {why}"),
                        None => continue,
                    },
                    Merger::ByHand(words) => match by_hand() {
                        Some(why) if why.contains(words) => continue,
                        Some(why) => format!("by hand, since it {why}"),
                        None => "merged by itself".to_owned(),
                    },
                    Merger::KeptBy(job) if merge.spares(repo, job, &changed) => {
                        format!("spared when {job} is red")
                    }
                    Merger::KeptBy(_) => continue,
                };
                unmet.push(format!("{file} of {repo} is {said}"));
            }
        }
        Ok(unmet)
    }
}

impl Asked for LimitsLine {
    const KIND: &'static str = "limits";

    fn why(&self) -> &str {
        &self.why
    }

    fn unmet(&self, checkout: &Checkout) -> Result<Vec<String>, String> {
        let mut unmet = Vec::new();
        for member in &self.members.0 {
            for piece in &self.work.0 {
                let over = match piece {
                    Piece::Message(text) => checkout
                        .limits
                        .over(member, Work::Message(text))
                        .map(|over| over.to_string()),
                    Piece::Row(repos) => checkout
                        .limits
                        .over(member, Work::Row(repos))
                        .map(|over| over.to_string()),
                    Piece::Any => {
                        checkout.limits.off(member).map(|limit| limit.to_string())
                    }
                };
                let said = match (&self.gives, over) {
                    (Taken::Taken, None) => continue,
                    (Taken::Over(words), Some(over)) if over.contains(words) => continue,
                    (_, Some(over)) => format!("it is kept from {member}: {over}"),
                    (_, None) => format!("{member} takes it"),
                };
                unmet.push(format!("{piece:?}: {said}"));
            }
        }
        Ok(unmet)
    }
}

impl Asked for NameLine {
    const KIND: &'static str = "name";

    fn why(&self) -> &str {
        &self.why
    }

    fn unmet(&self, checkout: &Checkout) -> Result<Vec<String>, String> {
        let mut unmet = Vec::new();
        for line in &self.texts.0 {
            let text = checkout.filled(line, "")?;
            let held = !checkout.names.text(&text).is_empty();
            if held != self.held {
                unmet.push(format!(
                    "{line:?} {}",
                    if held { "is held back" } else { "goes out" }
                ));
            }
        }
        Ok(unmet)
    }
}
