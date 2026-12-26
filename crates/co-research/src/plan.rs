//! The plan of a research: `research.toml`, and the texts beside it that it names.

use std::{
    collections::BTreeSet,
    fs,
    num::NonZeroUsize,
    path::{
        Component,
        Path,
        PathBuf,
    },
};

use co_core::{
    CompanyRoles,
    IfThere as _,
};
use serde::{
    Deserialize,
    Serialize,
};
use thiserror::Error;

use crate::{
    Lack,
    Lacks,
    ResearchError,
};

/// The name of a research, an arm or a case, which is a file's name too: lowercase letters, digits and dashes.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Name(String);

/// A text that is no [`Name`].
#[derive(Clone, Debug, Error, PartialEq, Eq)]
#[error(
    "{0:?} is no name: lowercase letters, digits and dashes, a letter first, 40 at most"
)]
pub struct BadName(String);

co_core::checked_text!(
    Name,
    |text| {
        text.len() <= 40
            && text.starts_with(|c: char| c.is_ascii_lowercase())
            && text
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    },
    BadName,
    BadName
);

/// A share of all, from 0 to 100.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(try_from = "u8")]
pub struct Percent(u8);

/// More than all.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
#[error("{0} percent is more than all")]
pub struct BadPercent(u8);

impl TryFrom<u8> for Percent {
    type Error = BadPercent;

    fn try_from(percent: u8) -> Result<Percent, BadPercent> {
        match percent {
            0..=100 => Ok(Percent(percent)),
            _ => Err(BadPercent(percent)),
        }
    }
}

impl Name {
    /// The name as it is written.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Percent {
    /// The number.
    pub fn get(self) -> u8 {
        self.0
    }
}

/// When an arm is better than today's. Shares, since two arms may give different numbers of answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bar {
    /// Its share of hits is at least so many points above today's.
    pub hits_percent: Percent,
    /// Its share of false alarms is at most so many points above today's.
    pub false_alarms_percent: Percent,
}

/// What an arm asks an agent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Asks {
    /// What `co` asks its role today.
    Today,
    /// These questions, each once the one before is answered.
    Steps(Vec<String>),
}

impl Asks {
    /// How many answers it takes to its end.
    pub fn steps(&self) -> usize {
        match self {
            Asks::Today => 1,
            Asks::Steps(steps) => steps.len(),
        }
    }
}

/// One way to ask, which is compared with the others.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Arm {
    /// Its name, which no agent and no judge hears.
    pub name: Name,
    /// What it asks.
    pub asks: Asks,
    /// The role whose card the agent gets, by its key in `roles.toml`.
    pub role: String,
    /// How many agents answer each case.
    pub runs: NonZeroUsize,
}

/// What is known of a case's design.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Design {
    /// A better one is known: this key says what counts as a hit.
    Better(String),
    /// It is right as it is: whoever wants another raises a false alarm.
    Good,
}

/// What each arm is tried on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Case {
    /// Its name.
    pub name: Name,
    /// What the code has to do.
    pub goals: String,
    /// What its owner accepted already, so that no agent finds it again.
    pub accepted: String,
    /// What is known of its design.
    pub design: Design,
    /// The folder of the code that the agent reads.
    pub code: PathBuf,
    /// Whether it is kept back, for the arms that did best on the others.
    pub decides: bool,
}

/// A research in which each question is answered and each text is there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    /// What one wants to know.
    pub question: String,
    /// Why something of it can't run at the same time as the rest; none where all of it can.
    pub beside: Option<String>,
    /// When an arm is better than today's.
    pub bar: Bar,
    /// The ways that are compared, one of them today's.
    pub arms: Vec<Arm>,
    /// What they are tried on.
    pub cases: Vec<Case>,
}

/// `research.toml` as it is written.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Written {
    #[serde(default)]
    question: String,
    beside: Option<String>,
    bar: Option<Bar>,
    #[serde(default)]
    arm: Vec<WrittenArm>,
    #[serde(default)]
    case: Vec<WrittenCase>,
}

/// An `[[arm]]`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WrittenArm {
    name: Name,
    asks: WrittenAsks,
    role: String,
    runs: NonZeroUsize,
}

/// The `asks` of an arm: `"today"`, or a file for each step.
#[derive(Deserialize)]
#[serde(untagged, expecting = "`asks` is \"today\" or a list of files")]
enum WrittenAsks {
    Today(Today),
    Files(Vec<PathBuf>),
}

/// The word for what `co` asks today.
#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Today {
    Today,
}

/// A `[[case]]`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WrittenCase {
    name: Name,
    goals: PathBuf,
    accepted: PathBuf,
    key: Option<PathBuf>,
    #[serde(default)]
    good: bool,
    code: PathBuf,
    #[serde(default)]
    decides: bool,
}

impl Written {
    /// The plan, its texts read from `folder`; refused with all that it lacks at once.
    pub(crate) fn checked(
        self,
        folder: &Path,
        roles: &CompanyRoles,
    ) -> Result<Plan, ResearchError> {
        let mut desk = Desk {
            folder,
            lacks: Vec::new(),
        };
        if self.question.trim().is_empty() {
            desk.lacks.push(Lack::Question);
        }
        match self.bar {
            None => desk.lacks.push(Lack::Bar),
            Some(bar) if bar.hits_percent.get() == 0 => desk.lacks.push(Lack::LowBar),
            Some(_) => {}
        }
        desk.once(self.arm.iter().map(|arm| &arm.name));
        desk.once(self.case.iter().map(|case| &case.name));
        let arms = self.arm.into_iter().map(|arm| desk.arm(arm, roles));
        let arms = arms.collect::<Result<Vec<_>, _>>()?;
        let today = arms.iter().filter(|arm| arm.asks == Asks::Today).count();
        if today != 1 {
            desk.lacks.push(Lack::Today(today));
        }
        if today == arms.len() {
            desk.lacks.push(Lack::OtherWay);
        }
        // Told from what is written: a case whose key is still empty has said that it has one.
        let first = || self.case.iter().filter(|case| !case.decides);
        if !first().any(|case| case.key.is_some()) {
            desk.lacks.push(Lack::Hit);
        }
        if !first().any(|case| case.good) {
            desk.lacks.push(Lack::Good);
        }
        let cases = self.case.into_iter().map(|case| desk.case(case));
        let cases = cases.collect::<Result<Vec<_>, _>>()?;
        match self.bar {
            Some(bar) if desk.lacks.is_empty() => Ok(Plan {
                question: self.question,
                beside: self.beside,
                bar,
                arms,
                cases,
            }),
            _ => Err(ResearchError::NotReady {
                file: folder.join(crate::Research::FILE),
                lacks: Lacks(desk.lacks),
            }),
        }
    }
}

/// Reads what a plan names, and keeps what it lacks. What it reads in place of a text that is lacking is empty, and no
/// plan comes of it.
struct Desk<'f> {
    folder: &'f Path,
    lacks: Vec<Lack>,
}

impl Desk<'_> {
    /// Each of `names` stands once.
    fn once<'n>(&mut self, names: impl Iterator<Item = &'n Name>) {
        let mut seen = BTreeSet::new();
        let twice = names.filter(|name| !seen.insert(*name));
        self.lacks.extend(twice.cloned().map(Lack::Twice));
    }

    /// `path` in the folder; none where it leads out of it.
    fn inside(&mut self, of: &str, path: &Path) -> Option<PathBuf> {
        let below = path
            .components()
            .all(|part| matches!(part, Component::Normal(_)));
        if !below {
            self.lacks.push(Lack::Outside {
                of: of.to_owned(),
                path: path.to_owned(),
            });
        }
        below.then(|| self.folder.join(path))
    }

    /// The text of the file `path`, which is `of` somebody.
    fn text(&mut self, of: String, path: &Path) -> Result<String, ResearchError> {
        let Some(file) = self.inside(&of, path) else {
            return Ok(String::new());
        };
        let text = fs::read_to_string(&file).if_there();
        let text = text
            .map_err(ResearchError::unread(&file))?
            .unwrap_or_default();
        if text.trim().is_empty() {
            self.lacks.push(Lack::Text { of, file });
        }
        Ok(text)
    }

    /// The folder `path` of the code of `case`.
    fn code(&mut self, case: &Name, path: &Path) -> Result<PathBuf, ResearchError> {
        let Some(folder) = self.inside(&format!("case {case}, `code`"), path) else {
            return Ok(PathBuf::new());
        };
        let entries = fs::read_dir(&folder).if_there();
        let entries = entries.map_err(ResearchError::unread(&folder))?;
        if entries.is_none_or(|mut entries| entries.next().is_none()) {
            self.lacks.push(Lack::Code {
                case: case.clone(),
                folder: folder.clone(),
            });
        }
        Ok(folder)
    }

    fn arm(
        &mut self,
        arm: WrittenArm,
        roles: &CompanyRoles,
    ) -> Result<Arm, ResearchError> {
        let WrittenArm {
            name,
            asks,
            role,
            runs,
        } = arm;
        if !roles.has(&role) {
            self.lacks.push(Lack::Role {
                arm: name.clone(),
                role: role.clone(),
            });
        }
        let asks = match asks {
            WrittenAsks::Today(Today::Today) => Asks::Today,
            WrittenAsks::Files(files) => {
                if files.is_empty() {
                    self.lacks.push(Lack::Steps(name.clone()));
                }
                let steps = files
                    .iter()
                    .map(|file| self.text(format!("arm {name}, its question"), file));
                Asks::Steps(steps.collect::<Result<_, _>>()?)
            }
        };
        Ok(Arm {
            name,
            asks,
            role,
            runs,
        })
    }

    fn case(&mut self, case: WrittenCase) -> Result<Case, ResearchError> {
        let WrittenCase {
            name,
            goals,
            accepted,
            key,
            good,
            code,
            decides,
        } = case;
        if key.is_some() == good {
            self.lacks.push(Lack::KeyOrGood(name.clone()));
        }
        let design = match key {
            Some(key) => Design::Better(
                self.text(format!("case {name}, what counts as a hit"), &key)?,
            ),
            None => Design::Good,
        };
        Ok(Case {
            goals: self.text(format!("case {name}, what the code has to do"), &goals)?,
            accepted: self.text(
                format!(
                    "case {name}, what its owner accepted already, or that it is nothing"
                ),
                &accepted,
            )?,
            code: self.code(&name, &code)?,
            name,
            design,
            decides,
        })
    }
}
