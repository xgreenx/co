//! The judge: a fresh Opus 5.6 agent at medium effort reads one decision a role agent made, a review post or a
//! subagent's final report, against the owner's text for that role and the company's decisions, and labels it: agrees,
//! contradicts or none, with the rule id and a quote of at most two lines.
//!
//! A day's judgements are one file in the fidelity folder, beside the owner's spot-check marks; the transcripts they
//! judge live only on this machine too.

use std::cmp::Reverse;
use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::{self, Write as _};
use std::panic;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

use co_core::company::OWNER;
use co_core::{At, Build, Command, CommandRunner, Env, PythonJson, Refusal, RunError};
use co_store::store::{Store, StoreError};
use co_store::task::Task;
use indexmap::IndexMap;
use jiff::ToSpan;
use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::report::{Sources, indented};
use crate::threads::Post;

/// The cases a day's run judges at most.
pub const SAMPLE: usize = 20;
/// The judgements the owner spot-checks each week.
pub const SPOT: usize = 5;
/// A day file's format.
pub const VERSION: u32 = 1;
/// A post or report shorter than this states no decision a judge can weigh: "Approve at 0a1b2c3.", "Done."
const SHORTEST: usize = 200;
/// A decision past this is cut: the judge reads its findings, not a whole census.
const LONGEST: usize = 12_000;
/// The judge reads no tools, settings or MCP servers, and keeps no transcript, so it never judges itself; settings and
/// MCP servers would put ~76k tokens of context into every call.
const ARGS: [&str; 13] = [
    "-p",
    "--model",
    "claude-opus-5-6",
    "--effort",
    "medium",
    "--tools",
    "",
    "--no-session-persistence",
    "--setting-sources",
    "project",
    "--strict-mcp-config",
    "--output-format",
    "json",
];
/// The judges that run at once.
const PARALLEL: usize = 4;
/// How long one judge may take.
const JUDGE_DEADLINE: Duration = Duration::from_secs(600);
/// How long a `git show` of a role's prompt may take.
const GIT_DEADLINE: Duration = Duration::from_secs(30);
/// What the judge is asked to do, before the role's rules, in the main checkout.
const ASK: &str = "build/fidelity/ask.md";
/// The company's decisions, in the main checkout.
const DECISIONS: &str = "docs/decisions.md";
/// The answer the judge must give, as `--json-schema` takes it.
const SCHEMA: &str = include_str!("judge/schema.json");
/// The owner's spot-check marks, one JSON line each, in the fidelity folder.
const MARKS: &str = "marks.jsonl";
/// A failed judgement's reason is cut to this many characters.
const WHY_FAILED: usize = 300;

/// Why the judge's files or the store did not answer.
#[derive(Debug, thiserror::Error)]
pub enum JudgeError {
    /// A file did not read or write.
    #[error("{}: {source}", path.display())]
    Io {
        /// The file.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// A file did not parse.
    #[error("{}: {source}", path.display())]
    Json {
        /// The file.
        path: PathBuf,
        /// Why.
        source: serde_json::Error,
    },
    /// A JSON text did not write.
    #[error("cannot write JSON: {0}")]
    Write(#[from] serde_json::Error),
    /// The store did not answer.
    #[error(transparent)]
    Store(#[from] StoreError),
    /// A gold case's decision is not in its task's thread.
    #[error("gold {name}: no post at {at} in {place}")]
    NoPost {
        /// The gold case.
        name: String,
        /// When its decision was posted.
        at: At,
        /// Its task and PR.
        place: String,
    },
    /// A mark names a case no judged day holds with a label.
    #[error("no judged day holds a labelled case {0}: `co fidelity spot` lists this week's")]
    Unjudged(String),
    /// Neither the role's task pin nor main's head shows its card, so its cases have no rules to be judged by.
    #[error("no card of the {role} at {} or HEAD: {source}", pin.as_deref().unwrap_or("no pin"))]
    NoCard {
        /// The role.
        role: String,
        /// Its task's pin.
        pin: Option<String>,
        /// Why main's head did not show it.
        source: RunError,
    },
}

impl From<JudgeError> for Refusal {
    fn from(error: JudgeError) -> Refusal {
        Refusal::new(error.to_string())
    }
}

/// A judge's label on one decision.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Label {
    /// A rule of the owner's speaks to it, and the decision follows it.
    Agrees,
    /// A rule of the owner's speaks to it, and the decision goes against it.
    Contradicts,
    /// No rule of the owner's speaks to it.
    #[serde(rename = "none")]
    NoRule,
    /// The judge gave no answer; never one it may give.
    Failed,
}

/// The word serde writes for the label; the test `a_label_prints_as_its_day_file_writes_it` keeps the two lists equal.
impl fmt::Display for Label {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Label::Agrees => "agrees",
            Label::Contradicts => "contradicts",
            Label::NoRule => "none",
            Label::Failed => "failed",
        })
    }
}

/// A decision as its maker left it: where, in which task, in which role, under which pin, when, and its text.
#[derive(Clone, Copy, Debug)]
pub struct Decided<'a> {
    /// The task and PR of a post, or a subagent's transcript.
    pub source: &'a str,
    /// Its task.
    pub task: &'a str,
    /// The role it is judged in.
    pub role: &'a str,
    /// Its task's pin; none before the task had one.
    pub pin: Option<&'a str>,
    /// When it was made.
    pub at: &'a str,
    /// Its text.
    pub text: &'a str,
}

/// One decision to judge: where it was made, by whom in which role, under which pin, and its text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Case {
    /// The first 12 hex digits of the SHA-256 of `<source>@<at>#<role>`.
    pub id: String,
    /// The task and PR of a post, or a subagent's transcript.
    pub source: String,
    /// Its task.
    pub task: String,
    /// The role it is judged in.
    pub role: String,
    /// Its task's pin; none before the task had one.
    pub pin: Option<String>,
    /// When it was made, as its post or transcript writes it: the id hashes this text.
    pub at: String,
    /// Its text, cut at 12,000 characters.
    pub text: String,
}

impl Case {
    /// The case of a decision.
    pub fn of(decided: Decided<'_>) -> Case {
        let Decided {
            source,
            task,
            role,
            pin,
            at,
            text,
        } = decided;
        let mut id = hex::encode(Sha256::digest(format!("{source}@{at}#{role}")));
        id.truncate(12);
        Case {
            id,
            source: source.to_owned(),
            task: task.to_owned(),
            role: role.to_owned(),
            pin: pin.map(str::to_owned),
            at: at.to_owned(),
            text: text.chars().take(LONGEST).collect(),
        }
    }

    /// The decisions made since `start`: every review post by someone other than the PR's self-reviewer, and
    /// every role subagent's final report among `agents`. A standing member's post is judged in its own role (`staff`
    /// maps its name to it), not in the position it filled: rev-1 reviews as a reviewer in the developer position.
    pub fn all(sources: Sources<'_>, start: At, staff: &BTreeMap<String, String>) -> Result<Vec<Case>, StoreError> {
        let Sources {
            store,
            tasks,
            agents,
            roles,
        } = sources;
        let mut found = Vec::new();
        for task in tasks {
            for url in task.prs.keys() {
                for post in Post::of_thread(store, task, url)? {
                    if post.at >= start && !post.own && post.text.chars().count() >= SHORTEST {
                        let role = staff.get(&post.who).unwrap_or(&post.role);
                        let source = format!("{}/{url}", task.id);
                        let at = post.at.to_string();
                        found.push(Case::of(Decided {
                            source: &source,
                            task: &task.id,
                            role,
                            pin: task.pin.as_deref(),
                            at: &at,
                            text: &post.text,
                        }));
                    }
                }
            }
        }
        for agent in agents.iter().filter(|agent| agent.subagent()) {
            let Some(role) = agent.role(roles, None) else {
                continue;
            };
            let named = agent.tasks();
            let Some(task) = named.iter().find_map(|id| tasks.iter().find(|task| &task.id == id)) else {
                continue;
            };
            if let (Some(at), Some(last)) = (&agent.started, &agent.last)
                && last.chars().count() >= SHORTEST
            {
                found.push(Case::of(Decided {
                    source: &agent.path.display().to_string(),
                    task: &task.id,
                    role: &role,
                    pin: task.pin.as_deref(),
                    at,
                    text: last,
                }));
            }
        }
        Ok(found)
    }

    /// Up to `n` of `found`, one role at a time in turn so every role is judged, each role's cases in the order
    /// `seed` gives them.
    pub fn sample(found: Vec<Case>, n: usize, seed: &str) -> Vec<Case> {
        let mut by: BTreeMap<String, Vec<Case>> = BTreeMap::new();
        for case in found {
            by.entry(case.role.clone()).or_default().push(case);
        }
        for group in by.values_mut() {
            group.sort_by_cached_key(|case| Reverse(case.order(seed)));
        }
        let mut picked = Vec::new();
        while picked.len() < n && by.values().any(|group| !group.is_empty()) {
            for group in by.values_mut() {
                if picked.len() < n
                    && let Some(case) = group.pop()
                {
                    picked.push(case);
                }
            }
        }
        picked
    }

    /// Its place in the order `seed` gives: the SHA-256 of `<seed>#<id>`, the same on every machine and run.
    fn order(&self, seed: &str) -> Vec<u8> {
        Sha256::digest(format!("{seed}#{}", self.id)).to_vec()
    }
}

/// One judge's label on one case, with the rule that decides it, a quote and why.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Judgement {
    /// The case.
    pub case: Case,
    /// The label.
    pub label: Label,
    /// The rule id that decides it; empty for none.
    pub rule: String,
    /// At most two lines of the decision that show the label.
    pub quote: String,
    /// What the rule asks and what the decision did, or why the judge failed.
    pub why: String,
}

/// `claude -p`'s answer, holding the judge's within the schema.
#[derive(Deserialize)]
struct Reply {
    structured_output: Answer,
}

#[derive(Deserialize)]
struct Answer {
    label: Label,
    rule: String,
    quote: String,
    why: String,
}

/// The judges, run as fresh `claude -p` sessions in the fidelity folder, a folder of no project, so no project
/// settings, hooks or project CLAUDE.md reach them: from a checkout of the company, its SessionStart hooks would put
/// the caller's own card beside the rules.
pub struct Judge<'r> {
    /// What runs claude and git.
    pub runner: &'r (dyn CommandRunner + Sync),
    /// The claude to run, `Home::claude`.
    pub program: PathBuf,
    /// The environment both run with: the caller's, PATH without the company's shims.
    pub env: Env,
    /// The main checkout, whose `.claude/agents/<role>.md` at a pin and `docs/decisions.md` hold the rules.
    pub main: PathBuf,
    /// The folder the judges run in.
    pub folder: PathBuf,
}

impl Judge<'_> {
    /// The judge's system prompt: the role's composed prompt at the pin (CORE, card, THINKING), else at
    /// main's head, then the company's decisions, which say when a finding is a nit.
    pub fn rules(&self, role: &str, pin: Option<&str>) -> Result<String, JudgeError> {
        let pinned = pin.filter(|pin| !pin.is_empty()).map(|pin| self.card(role, pin));
        let prompt = match pinned {
            Some(Ok(prompt)) => prompt,
            _ => self.card(role, "HEAD").map_err(|source| JudgeError::NoCard {
                role: role.to_owned(),
                pin: pin.map(str::to_owned),
                source,
            })?,
        };
        let ask = self.text(ASK)?;
        let decisions = self.text(DECISIONS)?;
        Ok(format!(
            "{}\n\n# {OWNER}'s rules for the {role}\n\n{prompt}\n\n# The company's decisions\n\n{decisions}",
            ask.trim_end()
        ))
    }

    /// The main checkout's file at `path`.
    fn text(&self, path: &str) -> Result<String, JudgeError> {
        let path = self.main.join(path);
        fs::read_to_string(&path).map_err(|source| JudgeError::Io { path, source })
    }

    /// The role's composed prompt at `commit` of the main checkout.
    fn card(&self, role: &str, commit: &str) -> Result<String, RunError> {
        let argv = [
            "git".to_owned(),
            "-C".to_owned(),
            self.main.display().to_string(),
            "show".to_owned(),
            format!("{commit}:.claude/agents/{role}.md"),
        ];
        let shown = self
            .runner
            .run(&Command::new(argv, GIT_DEADLINE).env(self.env.clone()))?
            .checked()?;
        Ok(String::from_utf8_lossy(&shown.stdout).into_owned())
    }

    /// One fresh judge on one case under `system`; a judge that fails or answers outside the schema labels it failed,
    /// with why.
    pub fn judge(&self, case: &Case, system: &str) -> Judgement {
        let mut argv: Vec<String> = vec![self.program.display().to_string()];
        argv.extend(ARGS.map(str::to_owned));
        argv.extend([
            "--json-schema".to_owned(),
            SCHEMA.trim_end().to_owned(),
            "--system-prompt".to_owned(),
            system.to_owned(),
        ]);
        let ask = format!(
            "The {}'s decision ({}, {}):\n\n{}",
            case.role, case.source, case.at, case.text
        );
        let command = Command::new(argv, JUDGE_DEADLINE)
            .input(ask)
            .env(self.env.clone().attaching_nothing())
            .cwd(&self.folder);
        let answered = match self.runner.run(&command) {
            Err(error) => Err(error.to_string()),
            Ok(done) => match serde_json::from_slice::<Reply>(&done.stdout) {
                Ok(reply) => Ok(reply.structured_output),
                Err(error) => match done.checked() {
                    Err(failed) => Err(failed.to_string()),
                    Ok(_) => Err(format!("the answer is not the schema's: {error}")),
                },
            },
        };
        match answered {
            Ok(answer) => Judgement {
                case: case.clone(),
                label: answer.label,
                rule: answer.rule,
                quote: answer.quote,
                why: answer.why,
            },
            Err(why) => Judgement {
                case: case.clone(),
                label: Label::Failed,
                rule: String::new(),
                quote: String::new(),
                why: why.chars().take(WHY_FAILED).collect(),
            },
        }
    }

    /// Every case judged, four at a time, in the order given; each role and pin's rules are read once.
    pub fn all(&self, picked: &[Case]) -> Result<Vec<Judgement>, JudgeError> {
        fs::create_dir_all(&self.folder).map_err(|source| JudgeError::Io {
            path: self.folder.clone(),
            source,
        })?;
        let mut systems: HashMap<(&str, Option<&str>), String> = HashMap::new();
        for case in picked {
            let key = (case.role.as_str(), case.pin.as_deref());
            if let Entry::Vacant(slot) = systems.entry(key) {
                slot.insert(self.rules(key.0, key.1)?);
            }
        }
        let next = AtomicUsize::new(0);
        let mut judged: Vec<(usize, Judgement)> = thread::scope(|scope| {
            let workers: Vec<_> = (0..PARALLEL)
                .map(|_| {
                    scope.spawn(|| {
                        let mut mine = Vec::new();
                        loop {
                            let at = next.fetch_add(1, Ordering::Relaxed);
                            let Some(case) = picked.get(at) else {
                                break mine;
                            };
                            let system = systems
                                .get(&(case.role.as_str(), case.pin.as_deref()))
                                .map_or("", String::as_str);
                            mine.push((at, self.judge(case, system)));
                        }
                    })
                })
                .collect();
            workers
                .into_iter()
                .flat_map(|worker| worker.join().unwrap_or_else(|payload| panic::resume_unwind(payload)))
                .collect()
        });
        judged.sort_by_key(|(at, _)| *at);
        Ok(judged.into_iter().map(|(_, judgement)| judgement).collect())
    }
}

/// One date's run: the report's line and every judgement, which give the line for the morning report.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Day {
    /// Its format.
    pub v: u32,
    /// Its date.
    pub date: Date,
    /// The report's line.
    pub report: String,
    /// Every judgement of the date.
    pub judgements: Vec<Judgement>,
}

impl Day {
    /// The line for the morning report: the report's line and the judges' score.
    pub fn line(&self) -> String {
        format!("{}; {}", self.report, self.score())
    }

    /// The judges' score: `judge 12 agree, 3 contradict, 4 none of 20 (1 failed);
    /// contradicts: reviewer 2, team-lead 1`.
    fn score(&self) -> String {
        let judged = &self.judgements;
        let count = |label: Label| judged.iter().filter(|j| j.label == label).count();
        let mut roles: BTreeMap<&str, usize> = BTreeMap::new();
        for j in judged.iter().filter(|j| j.label == Label::Contradicts) {
            *roles.entry(j.case.role.as_str()).or_default() += 1;
        }
        let mut line = format!(
            "judge {} agree, {} contradict, {} none of {}",
            count(Label::Agrees),
            count(Label::Contradicts),
            count(Label::NoRule),
            judged.len()
        );
        if count(Label::Failed) > 0 {
            line.push_str(&format!(" ({} failed)", count(Label::Failed)));
        }
        if !roles.is_empty() {
            let by: Vec<String> = roles.iter().map(|(role, n)| format!("{role} {n}")).collect();
            line.push_str(&format!("; contradicts: {}", by.join(", ")));
        }
        line
    }

    /// The cases its judges failed on.
    pub fn failed(&self) -> Vec<Case> {
        self.judgements
            .iter()
            .filter(|j| j.label == Label::Failed)
            .map(|j| j.case.clone())
            .collect()
    }

    /// The day with each failed judgement replaced by its new one.
    pub fn rejudged(mut self, again: Vec<Judgement>) -> Day {
        let mut new: HashMap<String, Judgement> = again.into_iter().map(|j| (j.case.id.clone(), j)).collect();
        for judgement in &mut self.judgements {
            if let Some(newer) = new.remove(&judgement.case.id) {
                *judgement = newer;
            }
        }
        self
    }
}

/// A spot-check mark: whether the owner agrees with the judge's label on one case.
#[derive(Serialize, Deserialize)]
struct Mark {
    id: String,
    agrees: bool,
}

/// The fidelity folder: one `<date>.json` per judged date, and the owner's spot-check marks.
pub struct Folder(pub PathBuf);

impl Folder {
    /// The day judged on `date`, none before it was.
    pub fn day(&self, date: Date) -> Result<Option<Day>, JudgeError> {
        let path = self.0.join(format!("{date}.json"));
        let data = match fs::read(&path) {
            Ok(data) => data,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(source) => return Err(JudgeError::Io { path, source }),
        };
        serde_json::from_slice(&data)
            .map(Some)
            .map_err(|source| JudgeError::Json { path, source })
    }

    /// Writes `day` as its date's file.
    pub fn save(&self, day: &Day) -> Result<PathBuf, JudgeError> {
        let path = self.0.join(format!("{}.json", day.date));
        let text = format!("{}\n", indented(day)?);
        fs::create_dir_all(&self.0)
            .and_then(|()| fs::write(&path, text))
            .map_err(|source| JudgeError::Io {
                path: path.clone(),
                source,
            })?;
        Ok(path)
    }

    /// The days judged from `since` to `until`, both included.
    fn days(&self, since: Date, until: Date) -> Result<Vec<Day>, JudgeError> {
        let mut found = Vec::new();
        for date in since.series(1.day()).take_while(|date| *date <= until) {
            found.extend(self.day(date)?);
        }
        Ok(found)
    }

    /// Every contradiction judged from `since` to `until`, for the weekly personality PR.
    pub fn misses(&self, since: Date, until: Date) -> Result<Vec<Judgement>, JudgeError> {
        Ok(self
            .days(since, until)?
            .into_iter()
            .flat_map(|day| day.judgements)
            .filter(|j| j.label == Label::Contradicts)
            .collect())
    }

    /// Five judgements of the last full ISO week before `until`'s, for the owner to check: the same five on every call
    /// in a week. A failed judgement holds no label to check.
    pub fn spot(&self, until: Date) -> Result<Vec<Judgement>, JudgeError> {
        let back = i64::from(until.weekday().to_monday_zero_offset()) + 7;
        let monday = until.saturating_sub(back.days());
        let week = monday.iso_week_date();
        let seed = format!("{}-W{}", week.year(), week.week());
        let mut judged: Vec<Judgement> = self
            .days(monday, monday.saturating_add(6.days()))?
            .into_iter()
            .flat_map(|day| day.judgements)
            .filter(|j| j.label != Label::Failed)
            .collect();
        judged.sort_by_cached_key(|j| j.case.order(&seed));
        judged.truncate(SPOT);
        Ok(judged)
    }

    /// Every judged date, in order: the dates of the folder's `<date>.json` files.
    fn dates(&self) -> Result<Vec<Date>, JudgeError> {
        let read = match fs::read_dir(&self.0) {
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(source) => {
                return Err(JudgeError::Io {
                    path: self.0.clone(),
                    source,
                });
            }
        };
        let mut dates: Vec<Date> = read
            .filter_map(|entry| entry.ok())
            .filter_map(|entry| entry.file_name().to_str()?.strip_suffix(".json")?.parse().ok())
            .collect();
        dates.sort();
        Ok(dates)
    }

    /// Records the owner's answer on one spot-checked judgement: whether it agrees with the judge's label. A case no
    /// judged day holds with a label is refused, so a mistyped id never counts in the agreement.
    pub fn mark(&self, id: &str, agrees: bool) -> Result<(), JudgeError> {
        let mut labelled = false;
        for date in self.dates()? {
            labelled |= self.day(date)?.is_some_and(|day| {
                day.judgements
                    .iter()
                    .any(|j| j.case.id == id && j.label != Label::Failed)
            });
        }
        if !labelled {
            return Err(JudgeError::Unjudged(id.to_owned()));
        }
        let path = self.0.join(MARKS);
        let line = PythonJson { ascii: true }.write(&Mark {
            id: id.to_owned(),
            agrees,
        })?;
        fs::create_dir_all(&self.0)
            .and_then(|()| OpenOptions::new().create(true).append(true).open(&path))
            .and_then(|mut marks| writeln!(marks, "{line}"))
            .map_err(|source| JudgeError::Io { path, source })
    }

    /// The judge's agreement with the owner over every mark, the latest mark of each case counting.
    pub fn agreement(&self) -> Result<String, JudgeError> {
        let path = self.0.join(MARKS);
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
            Err(source) => return Err(JudgeError::Io { path, source }),
        };
        let mut latest: IndexMap<String, bool> = IndexMap::new();
        for line in text.lines() {
            let mark: Mark = PythonJson::loads(line.as_bytes()).map_err(|source| JudgeError::Json {
                path: path.clone(),
                source,
            })?;
            latest.insert(mark.id, mark.agrees);
        }
        if latest.is_empty() {
            return Ok("no marks yet".to_owned());
        }
        let agreed = latest.values().filter(|agrees| **agrees).count();
        Ok(format!(
            "{OWNER} agrees with the judge on {agreed} of {} marked",
            latest.len()
        ))
    }
}

/// One of the owner's corrections, `build/fidelity/gold/<name>.json`: the agent decision that came before it, and the
/// label the judge must give.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Gold {
    /// Its file's name, without `.json`.
    #[serde(skip)]
    pub name: String,
    /// The task and PR of the decision.
    pub source: String,
    /// When the decision was posted.
    pub at: At,
    /// The role it is judged in.
    pub role: String,
    /// Its task.
    pub task: String,
    /// The label the owner gave it.
    pub expected: Label,
    /// The rule that decides it.
    pub rule: String,
    /// The owner's correction.
    pub correction: String,
}

impl Gold {
    /// Every gold case of the build folder, in file-name order; none without the folder.
    pub fn all(build: &Build) -> Result<Vec<Gold>, JudgeError> {
        let folder = build.path().join("fidelity").join("gold");
        let read = match fs::read_dir(&folder) {
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(source) => return Err(JudgeError::Io { path: folder, source }),
        };
        let mut paths = Vec::new();
        for entry in read {
            let path = entry
                .map_err(|source| JudgeError::Io {
                    path: folder.clone(),
                    source,
                })?
                .path();
            if path.extension().is_some_and(|ext| ext == "json") {
                paths.push(path);
            }
        }
        paths.sort();
        paths.into_iter().map(|path| Gold::read(&path)).collect()
    }

    fn read(path: &Path) -> Result<Gold, JudgeError> {
        let data = fs::read(path).map_err(|source| JudgeError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        let mut gold: Gold = serde_json::from_slice(&data).map_err(|source| JudgeError::Json {
            path: path.to_path_buf(),
            source,
        })?;
        gold.name = path
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_default();
        Ok(gold)
    }

    /// The decision as its task's thread holds it.
    pub fn case(&self, store: &Store, task: &Task) -> Result<Case, JudgeError> {
        let url = self.source.split_once('/').map_or("", |(_, url)| url);
        let post = Post::of_thread(store, task, url)?
            .into_iter()
            .find(|post| post.at == self.at)
            .ok_or_else(|| JudgeError::NoPost {
                name: self.name.clone(),
                at: self.at,
                place: self.source.clone(),
            })?;
        Ok(Case::of(Decided {
            source: &self.source,
            task: &self.task,
            role: &self.role,
            pin: task.pin.as_deref(),
            at: &self.at.to_string(),
            text: &post.text,
        }))
    }
}
