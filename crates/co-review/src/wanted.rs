//! What a member names and says with a take, and what the take asks before it gives anything.

use std::{
    collections::HashSet,
    fmt,
};

use co_core::{
    AnsweredPoint,
    PointAnswered,
    Refusal,
    TakeSaid,
    TaskId,
};
use co_store::{
    Label,
    Row,
};

use crate::{
    allowance::InWork,
    before_code::PointsTaken,
};

/// The most other rows a take names.
const NAMED: usize = 5;

/// The rows a take names, and what the member says with it.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Wanted {
    /// Each row, by its id or by more of its label's first words.
    pub rows: Vec<String>,
    /// Why it takes them so.
    pub said: TakeSaid,
    /// How it builds the points of the owner that they name.
    pub points: Vec<AnsweredPoint>,
}

impl From<&str> for Wanted {
    fn from(row: &str) -> Wanted {
        Wanted {
            rows: vec![row.to_owned()],
            ..Wanted::default()
        }
    }
}

/// What a take comes to, before it is written.
pub(crate) struct Filled<'a> {
    /// The task.
    pub(crate) task: &'a TaskId,
    /// The rows the member names, each with the words it used.
    pub(crate) named: Vec<(&'a str, &'a Row)>,
    /// Why the take gives none of these, which the member names too.
    pub(crate) gone: &'a [Refusal],
    /// What the member has in work with everything the take gives.
    pub(crate) in_work: InWork,
    /// The other free rows of the task that the member could take now, the nearest first.
    pub(crate) others: Vec<Row>,
    /// The big rows it gives of which no take said yet why they stay whole; none where the settings don't ask it.
    pub(crate) big: Vec<&'a Row>,
    /// What the member says.
    pub(crate) said: &'a TakeSaid,
    /// What it says of the points of the owner that the rows build, and those it says nothing of.
    pub(crate) points: PointsTaken,
}

/// What a take asks for.
enum TakeAsk {
    /// One more of these, or why none of them: the member stays under the aim, and they would fit.
    More(Vec<Row>),
    /// Why several rows go past the aim.
    OneArea,
    /// Why nobody else can do a part of these big rows now.
    Whole(Vec<String>),
    /// How each point of the owner is built that nobody answered.
    Points,
}

/// Everything a take asks at once, before it gives anything.
struct TakeAsks<'a> {
    filled: Filled<'a>,
    missing: Vec<TakeAsk>,
}

impl Filled<'_> {
    /// What of the member's words is kept with the take: the answers it asked for. Everything that is missing, where
    /// something is.
    pub(crate) fn asks(self) -> Result<(TakeSaid, Vec<PointAnswered>), Refusal> {
        let mut missing = Vec::new();
        let mut kept = TakeSaid {
            mend: self.said.mend.clone(),
            ..TakeSaid::default()
        };
        if !self.points.open.is_empty() {
            missing.push(TakeAsk::Points);
        }
        let mut asked = |ask: TakeAsk| {
            let (said, keeps) = match ask {
                TakeAsk::Points => return,
                TakeAsk::More(_) => (&self.said.alone, &mut kept.alone),
                TakeAsk::OneArea => (&self.said.because, &mut kept.because),
                TakeAsk::Whole(_) => (&self.said.whole, &mut kept.whole),
            };
            match said {
                Some(said) => *keeps = Some(said.clone()),
                None => missing.push(ask),
            }
        };
        if self.in_work.past() {
            asked(TakeAsk::OneArea);
        }
        let left = self.in_work.left();
        let fits = |row: &&Row| {
            row.points.is_some() && (1..=left).contains(&InWork::weight(row))
        };
        let more: Vec<Row> = self.others.iter().filter(fits).cloned().collect();
        if self.in_work.short() && !more.is_empty() {
            asked(TakeAsk::More(more));
        }
        let big = self.big.iter();
        let big: Vec<String> = big
            .map(|row| format!("{} ({})", row.id(), InWork::weight(row)))
            .collect();
        if !big.is_empty() {
            asked(TakeAsk::Whole(big));
        }
        match missing.is_empty() {
            true => Ok((kept, self.points.answered)),
            false => Err(Refusal::of(TakeAsks {
                filled: self,
                missing,
            })),
        }
    }
}

impl TakeAsks<'_> {
    /// `text` as one word of a shell's command.
    fn quoted(text: &str) -> String {
        format!("'{}'", text.replace('\'', r"'\''"))
    }

    /// The command that takes the same rows and `more`, with what was said and a place for each answer that is missing,
    /// but for the one that `more` answers.
    fn command(&self, more: Option<&Row>) -> String {
        let Filled {
            task, named, said, ..
        } = &self.filled;
        let mut command = format!("co take {task}");
        let rows = named
            .iter()
            .map(|(words, _)| *words)
            .chain(more.map(Row::id));
        for (at, words) in rows.enumerate() {
            command += if at == 0 { " " } else { " --with " };
            let plain = words
                .chars()
                .all(|c| c.is_alphanumeric() || "-_.".contains(c));
            command += &if plain {
                words.to_owned()
            } else {
                TakeAsks::quoted(words)
            };
        }
        for (flag, said) in [
            ("alone", &said.alone),
            ("because", &said.because),
            ("whole", &said.whole),
            ("mend", &said.mend),
        ] {
            let asked = self.missing.iter().any(|ask| match ask {
                TakeAsk::More(_) => flag == "alone" && more.is_none(),
                TakeAsk::OneArea => flag == "because",
                TakeAsk::Whole(_) => flag == "whole",
                TakeAsk::Points => false,
            });
            match said {
                Some(said) => command += &format!(" --{flag} {}", TakeAsks::quoted(said)),
                None if asked => command += &format!(" --{flag} \"<why>\""),
                None => {}
            }
        }
        let PointsTaken { open, answered, .. } = &self.filled.points;
        let mut points: Vec<String> = answered
            .iter()
            .map(|one| TakeAsks::quoted(&one.answered.to_string()))
            .chain(open.iter().map(|one| format!("\"{}=<answer>\"", one.id())))
            .collect();
        // Two rows may build one point: its answer is for both.
        let mut seen = HashSet::new();
        points.retain(|point| seen.insert(point.clone()));
        for point in points {
            command += &format!(" --point {point}");
        }
        command
    }
}

/// The sum, everything that is asked, and the command that answers it.
impl fmt::Display for TakeAsks<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "nothing is taken yet. With this you have {}.",
            self.filled.in_work
        )?;
        for gone in self.filled.gone {
            write!(f, "\nLeft out: {}", gone.reason())?;
        }
        for ask in &self.missing {
            match ask {
                TakeAsk::More(rows) => {
                    f.write_str("\nTake one more that fits, the nearest first, or say why none of them goes with it:")?;
                    for row in rows.iter().take(NAMED) {
                        let (points, name) = (InWork::weight(row), Label::from(row.label.as_str()).name);
                        write!(f, "\n- `{}`: {points}, {name}", self.command(Some(row)))?;
                    }
                    if rows.len() > NAMED {
                        write!(f, "\n- {} more: `co take` lists them", rows.len() - NAMED)?;
                    }
                }
                TakeAsk::OneArea => f.write_str(
                    "\nThat is more than you should have at once. Are they the same area of code? Say why you take them \
                     together.",
                )?,
                TakeAsk::Whole(rows) => write!(
                    f,
                    "\nCan somebody else do a part of {} now? Then have your team lead make it a row of its own. Else say \
                     why not.",
                    rows.join(", ")
                )?,
                TakeAsk::Points => {
                    let PointsTaken { text, open, .. } = &self.filled.points;
                    write!(f, "\n{text}")?;
                    for point in open {
                        write!(f, "\n- {point}")?;
                    }
                    f.write_str(
                        "\nThe answer to each: `as asked`, `changed: <what> because <why>`, or `in <row>: <why>` where \
                         another open row builds it.",
                    )?;
                }
            }
        }
        write!(f, "\nRun: `{}`", self.command(None))
    }
}
