//! `build/expected.toml`: what a company's own settings and texts must answer. `co settings check` asks each line. A
//! line gives one or more cases of a kind, and in `why` what they hold.

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use co_core::company::{CHECKOUT, OWNER, WORK};
use co_core::{
    Build, Changed, Command, CommandRunner as _, Config, GateName, Group, Refusal, Repo, Ruling, StaffLimits, System,
    Work,
};
use co_roles::roles::{Catalog, Compose, Member, Part, Reviewer, Role, Templates};
use serde::Deserialize;

use crate::cmd::hook::call::{ToolCall, ToolInput, ToolResponse};
use crate::cmd::hook::closed::{Closed, Refused};
use crate::cmd::hook::triggers::Table;

/// The file, in `build/`.
pub(super) const FILE: &str = "expected.toml";
/// The task pin a brief names here; a line writes `{pin}`.
const PIN: &str = "cccccccccccccccccccccccccccccccccccccccc";
/// The personality commit a review brief names; `{personality}`.
const PERSONALITY: &str = "ffffffffffffffffffffffffffffffffffffffff";
/// The pull request a review brief is for; `{pr}`.
const PR: &str = "https://github.com/ada/company/pull/5";
/// The home a closed line is read in; `{home}`.
const HOME: &str = "/Users/someone";
/// The letters and digits that `{36}` stands for, repeated.
const LETTERS: &str = "a1B2c3D4e5F6";
/// How long the search for our names has for one text.
const SEARCH: Duration = Duration::from_secs(20);

/// The lines of each kind. A kind that is missing, empty or unknown is refused, so nobody empties the file unseen.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Expected {
    /// The tables of `build/` that a program of the company's own reads, each with that program's file.
    #[serde(default, rename = "read-by")]
    pub(super) read_by: BTreeMap<String, String>,
    text: Lines<TextLine>,
    trigger: Lines<TriggerLine>,
    closed: Lines<ClosedLine>,
    credential: Lines<CredentialLine>,
    groups: Lines<GroupsLine>,
    merge: Lines<MergeLine>,
    limits: Lines<LimitsLine>,
    name: Lines<NameLine>,
}

/// The lines of one kind, one at least.
#[derive(Debug, Deserialize)]
#[serde(try_from = "Vec<T>", bound = "T: Deserialize<'de>")]
struct Lines<T>(Vec<T>);

impl<T> TryFrom<Vec<T>> for Lines<T> {
    type Error = &'static str;

    fn try_from(lines: Vec<T>) -> Result<Self, Self::Error> {
        match lines.is_empty() {
            true => Err("a kind without a line"),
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
}

/// The texts of a `[[text]]`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Texts {
    /// The brief of each of these roles for `dev-api`, who reports to `lead-9`; the manager is `local_abc`.
    Brief(Vec<String>),
    /// That of every role that has one of the common kind.
    EveryBrief,
    /// The brief of each of these roles for a review of `{pr}` as `review-5`.
    Review(Vec<String>),
    /// These files of the checkout.
    File(Vec<String>),
}

/// `[[trigger]]`: a call and the rules of `triggers.toml` that it fires, no others.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TriggerLine {
    why: String,
    #[serde(default = "TriggerLine::shell")]
    tool: String,
    /// The commands of a shell, or the files of another tool; each is a case.
    #[serde(default = "TriggerLine::nothing")]
    given: Vec<String>,
    /// What the call printed; each is a case.
    #[serde(default = "TriggerLine::nothing")]
    printed: Vec<String>,
    /// What the conversation read of a call that failed; each is a case.
    #[serde(default)]
    failed: Vec<String>,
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
    lines: Vec<String>,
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
    texts: Vec<String>,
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
    files: Vec<String>,
    /// The groups in their order; one role of each approves.
    needs: Vec<Group>,
}

/// `[[merge]]`: who merges a change of each of these files.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct MergeLine {
    why: String,
    repositories: Vec<Repo>,
    files: Vec<String>,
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
    /// A person's.
    Person,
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
    members: Vec<String>,
    /// Each is a case.
    work: Vec<Piece>,
    gives: Taken,
}

/// A piece of work.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Piece {
    /// A message with this text.
    Message(String),
    /// A plan row in these repositories.
    Row(Vec<String>),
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
    texts: Vec<String>,
    held: bool,
}

impl Checkout {
    /// The brief of `role` for a member of a task.
    pub(super) fn brief(&self, role: &Role) -> Result<String, String> {
        let member = Member {
            task: "T-0001",
            name: "dev-api",
            manager: "local_abc",
            reports: "lead-9",
            runs: 10,
            about: None,
            pin: PIN,
        };
        self.compose().brief(role, &member).map_err(|e| e.to_string())
    }

    /// Its brief for a review.
    pub(super) fn review(&self, role: &Role) -> Result<String, String> {
        let reviewer = Reviewer {
            pr: PR,
            name: "review-5",
            manager: "local_abc",
            runs: 3,
            pin: PIN,
            personality: PERSONALITY,
        };
        self.compose().review(role, &reviewer).map_err(|e| e.to_string())
    }

    fn compose(&self) -> Compose<'_> {
        Compose {
            root: &self.root,
            catalog: &self.catalog,
        }
    }
}

/// What is wrong with one line.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Unmet {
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

/// What the lines are asked of: one checkout's settings and texts, each read once.
pub(super) struct Checkout {
    pub(super) root: PathBuf,
    pub(super) build: Build,
    pub(super) catalog: Catalog,
    config: Config,
    limits: StaffLimits,
    closed: Closed,
    table: Table,
}

impl Checkout {
    /// The settings of the checkout `root`.
    pub(super) fn of(root: &Path) -> Result<Checkout, Refusal> {
        let build = Build::at(root.join("build"));
        let refused =
            |what: &str, why: &dyn fmt::Display| Refusal::new(format!("build/{FILE} is not asked: {what}: {why}"));
        Ok(Checkout {
            catalog: Catalog::load(&build).map_err(|e| refused("the roles", &e))?,
            config: Config::load(&build).map_err(|e| refused("the settings", &e))?,
            limits: build.limits().map_err(|e| refused("limits.toml", &e))?,
            table: Table::of(&build).map_err(|e| refused("triggers.toml", &e))?,
            closed: Closed::of(root, Path::new(HOME))?,
            root: root.to_owned(),
            build,
        })
    }

    /// `text` with each blank filled, `role` for `{role}`. A brace around anything but small letters, digits and `:/-` is
    /// no blank; a blank that nothing fills is refused.
    fn filled(&self, text: &str, role: &str) -> Result<String, String> {
        let mut said = String::new();
        let mut rest = text;
        while let Some((before, from)) = rest.split_once('{') {
            said.push_str(before);
            let in_blank = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, ':' | '/' | '-');
            match from.split_once('}') {
                Some((blank, behind)) if !blank.is_empty() && blank.chars().all(in_blank) => {
                    said.push_str(&self.blank(blank, role)?);
                    rest = behind;
                }
                _ => {
                    said.push('{');
                    rest = from;
                }
            }
        }
        Ok(said + rest)
    }

    /// What `blank` stands for.
    fn blank(&self, blank: &str, role: &str) -> Result<String, String> {
        match blank.split_once(':') {
            Some(("part", path)) => return self.part(path),
            Some(("hex", length)) => return some("0a1b2c3d", length),
            _ => {}
        }
        if blank.chars().all(|c| c.is_ascii_digit()) {
            return some(LETTERS, blank);
        }
        Ok(match blank {
            "pin" => PIN.to_owned(),
            "personality" => PERSONALITY.to_owned(),
            "pr" => PR.to_owned(),
            "home" => HOME.to_owned(),
            "role" => role.to_owned(),
            "checkout" => CHECKOUT.to_string(),
            "work" => WORK.to_string(),
            "owner" => OWNER.to_string(),
            _ => return Err(format!("nothing fills the blank {{{blank}}}")),
        })
    }

    /// The shared part of a brief at `path`, without its ending.
    fn part(&self, path: &str) -> Result<String, String> {
        let part = Part::ALL
            .into_iter()
            .find(|part| part.path.trim_end_matches(".md") == path);
        let part = part.ok_or_else(|| format!("no part of a brief is at {path}"))?;
        Templates::under(&self.root).part(part, &[]).map_err(|e| e.to_string())
    }
}

/// `length` characters of `of`, repeated.
fn some(of: &str, length: &str) -> Result<String, String> {
    match length.parse() {
        Ok(length) if length <= 200 => Ok(of.chars().cycle().take(length).collect()),
        _ => Err(format!("{length:?} is no length up to 200")),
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
    /// Every line that `checkout` answers otherwise.
    pub(super) fn unmet(&self, checkout: &Checkout) -> Vec<Unmet> {
        let mut unmet = Vec::new();
        self.text.ask(checkout, &mut unmet);
        self.trigger.ask(checkout, &mut unmet);
        self.closed.ask(checkout, &mut unmet);
        self.credential.ask(checkout, &mut unmet);
        self.groups.ask(checkout, &mut unmet);
        self.merge.ask(checkout, &mut unmet);
        self.limits.ask(checkout, &mut unmet);
        self.name.ask(checkout, &mut unmet);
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
    fn texts(&self, checkout: &Checkout) -> Result<Vec<(String, String, String)>, String> {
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
            Ok((format!("the review brief of {}", role.key), text, role.key.clone()))
        };
        match &self.of {
            Texts::Brief(roles) => roles.iter().map(|key| brief(role(key)?)).collect(),
            Texts::EveryBrief => catalog
                .roles
                .values()
                .filter(|role| role.brief.is_empty())
                .map(brief)
                .collect(),
            Texts::Review(roles) => roles.iter().map(|key| review(role(key)?)).collect(),
            Texts::File(files) => files
                .iter()
                .map(|file| {
                    let text = std::fs::read_to_string(checkout.root.join(file)).map_err(|e| format!("{file}: {e}"))?;
                    Ok((file.clone(), text, String::new()))
                })
                .collect(),
        }
    }
}

impl Asked for TextLine {
    const KIND: &'static str = "text";

    fn why(&self) -> &str {
        &self.why
    }

    fn unmet(&self, checkout: &Checkout) -> Result<Vec<String>, String> {
        if self.has.is_empty() && self.lacks.is_empty() {
            return Err("it names no phrase".to_owned());
        }
        let mut unmet = Vec::new();
        for (name, text, role) in self.texts(checkout)? {
            let mut part = text.as_str();
            if let Some([from, to]) = &self.between {
                let start = part.find(from).ok_or_else(|| format!("{name} has no {from:?}"))?;
                part = &part[start..];
                let end = part
                    .find(to)
                    .ok_or_else(|| format!("{name} has no {to:?} behind {from:?}"))?;
                part = &part[..end];
            }
            let mut rest = part;
            for phrase in &self.has {
                let phrase = checkout.filled(phrase, &role)?;
                match rest.find(&phrase) {
                    Some(at) => rest = &rest[at + phrase.len()..],
                    None if part.contains(&phrase) => {
                        unmet.push(format!("{name} has {phrase:?} before the one above it"))
                    }
                    None => unmet.push(format!("{name} has no {phrase:?}")),
                }
            }
            for phrase in &self.lacks {
                let phrase = checkout.filled(phrase, &role)?;
                if part.contains(&phrase) {
                    unmet.push(format!("{name} has {phrase:?}"));
                }
            }
        }
        Ok(unmet)
    }
}

impl TriggerLine {
    fn shell() -> String {
        "Bash".to_owned()
    }

    fn nothing() -> Vec<String> {
        vec![String::new()]
    }

    /// Each call of it, with the words that name it.
    fn calls(&self) -> Vec<(String, ToolCall)> {
        let call = |given: &str, printed: &str| {
            let input = match self.tool.as_str() {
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
                tool_name: self.tool.clone(),
                tool_input: input,
                tool_response: Some(ToolResponse {
                    stdout: Some(printed.to_owned()),
                    ..ToolResponse::default()
                }),
                error: None,
            }
        };
        let mut calls = Vec::new();
        for given in &self.given {
            for printed in &self.printed {
                calls.push((
                    format!("{} {given:?} that printed {printed:?}", self.tool),
                    call(given, printed),
                ));
            }
        }
        if !self.failed.is_empty() {
            let failed = self.failed.iter().map(|error| {
                let call = ToolCall {
                    error: Some(error.clone()),
                    ..ToolCall::default()
                };
                (format!("a call that failed with {error:?}"), call)
            });
            calls = failed.collect();
        }
        calls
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
        let role = self.role.as_deref();
        let read = |rule: &str| role.is_none() || table.named(rule).is_some_and(|rule| rule.is_for(role));
        let mut unmet = Vec::new();
        for (name, call) in self.calls() {
            let said: Vec<_> = table
                .said_on(&call, Path::new("/no/such/disk"))
                .filter(|said| read(said.rule))
                .collect();
            let fired: Vec<&str> = said.iter().map(|said| said.rule).collect();
            if fired != self.fires {
                unmet.push(format!("{name} fires {}, not {}", listed(&fired), listed(&self.fires)));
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
        false => names.iter().map(AsRef::as_ref).collect::<Vec<_>>().join(", "),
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
        for line in &self.lines {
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
        for line in &self.texts {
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
        let said = |groups: &[Group]| listed(&groups.iter().map(|group| group.join(" or ")).collect::<Vec<_>>());
        let mut unmet = Vec::new();
        for file in &self.files {
            let one = [file.clone()];
            let needs = checkout.config.required(&self.repository, &one, GateName::Merge, &[]);
            if needs != self.needs {
                unmet.push(format!("{file} needs {}, not {}", said(&needs), said(&self.needs)));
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
        for repo in &self.repositories {
            for file in &self.files {
                let changed = [Changed {
                    path: file,
                    previous: None,
                    lines: Some(vec![&line]),
                }];
                let by_hand = || merge.by_hand(repo, &changed, []).map(|why| why.to_string());
                let company = || merge.ruling(repo, &changed, given) == Ruling::Company;
                let said = match &self.gives {
                    Merger::Company if !company() => "a person's to merge".to_owned(),
                    Merger::Person if company() => "the company's to merge".to_owned(),
                    Merger::ByItself => match by_hand() {
                        Some(why) => format!("by hand, since it {why}"),
                        None => continue,
                    },
                    Merger::ByHand(words) => match by_hand() {
                        Some(why) if why.contains(words) => continue,
                        Some(why) => format!("by hand, since it {why}"),
                        None => "merged by itself".to_owned(),
                    },
                    Merger::KeptBy(job) if merge.spares(repo, job, &changed) => format!("spared when {job} is red"),
                    Merger::Company | Merger::Person | Merger::KeptBy(_) => continue,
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
        for member in &self.members {
            for piece in &self.work {
                let over = match piece {
                    Piece::Message(text) => checkout
                        .limits
                        .over(member, Work::Message(text))
                        .map(|over| over.to_string()),
                    Piece::Row(repos) => checkout
                        .limits
                        .over(member, Work::Row(repos))
                        .map(|over| over.to_string()),
                    Piece::Any => checkout.limits.off(member).map(|limit| limit.to_string()),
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
        let search = checkout.build.path().join("names.sh").display().to_string();
        let mut unmet = Vec::new();
        for line in &self.texts {
            let text = checkout.filled(line, "")?;
            let search = Command::new([search.clone(), "text".to_owned()], SEARCH).input(text);
            let done = System::default().run(&search).map_err(|e| e.to_string())?;
            let held = match done.code {
                Some(0) => false,
                Some(1) => true,
                _ => return Err(format!("the search did not run: {}", done.said())),
            };
            if held != self.held {
                unmet.push(format!("{line:?} {}", if held { "is held back" } else { "goes out" }));
            }
        }
        Ok(unmet)
    }
}
