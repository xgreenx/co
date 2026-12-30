//! The other sides of a change's bonds put to its reviewers, and what a verdict says that it compared of them.

use std::{
    fmt,
    slice,
};

use co_github::GitHub;
use co_store::store::Store;
use indexmap::IndexMap;

use super::{
    AskedAt,
    HeadTexts,
    reviewing::{
        Asker,
        Numbered,
        Open,
        Part,
    },
};
use crate::{
    answers::{
        AddAnswers as _,
        AnswerLog,
        AskedPoint,
        RowBody,
        bonded::SideAnswered,
        given::GivenGrounds,
    },
    company::{
        Company,
        CompanyError,
    },
    form::Asks,
    sets::Questions,
    verdict::Judgment,
};

/// What stands above the other sides, and how the answers are written.
const ABOVE: &str =
    "This change does one thing with each of these, and `co pr diff <link>` shows one:";
const HOW: &str = r#"Answer each by its number in the findings file of your verdict, with what you compared of both:
"bonds": [{"bond": 1, "compared": "<what>", "finding": 1}]"#;

/// The other sides that a reviewer has still to compare.
pub(crate) struct ToCompare<'q> {
    points: Vec<AskedPoint>,
    /// The numbers of those compared.
    compared: Vec<usize>,
    /// The question about each.
    text: &'q str,
}

impl ToCompare<'_> {
    /// Those that are open, each with its number.
    fn open(&self) -> impl Iterator<Item = (usize, &AskedPoint)> {
        let all = (1..).zip(&self.points);
        all.filter(|(number, _)| !self.compared.contains(number))
    }

    /// Those that are open, as a form asks them.
    pub(crate) fn puts(&self) -> Vec<Asks> {
        let puts = self.open().map(|(number, point)| Asks {
            number,
            asks: Asks::words(&point.place, self.text),
            before: None,
        });
        puts.collect()
    }
}

impl fmt::Display for ToCompare<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.open().next().is_none() {
            return Ok(());
        }
        writeln!(f, "{ABOVE}")?;
        for (number, point) in self.open() {
            writeln!(f, "{number}. {}\n   {}", point.place, self.text.trim())?;
        }
        writeln!(f, "{HOW}")
    }
}

impl Company<'_, Store> {
    /// The other sides of the change at `texts` that this session has to compare as `asker`, as it reads them, recorded
    /// as put at their newest commits; none where none is open. A change whose other sides do not read is reviewed all
    /// the same.
    pub(crate) fn sides_open<'q, G: GitHub>(
        &self,
        texts: &HeadTexts<'_, G>,
        questions: &'q Questions,
        asker: &Asker,
    ) -> Option<ToCompare<'q>> {
        let asked = questions.bonds()?;
        match self.put_sides(texts, questions, asker) {
            Ok(points) => (!points.is_empty()).then(|| ToCompare {
                points,
                compared: Vec::new(),
                text: &asked.text,
            }),
            Err(why) => {
                tracing::warn!(%why, "co-review: the other sides of a change were not put, and its verdict waits for none");
                None
            }
        }
    }

    /// The other sides that this session has not compared as `asker` at their newest commits, recorded as put to it. What
    /// stands there already keeps its numbers.
    fn put_sides<G: GitHub>(
        &self,
        texts: &HeadTexts<'_, G>,
        questions: &Questions,
        asker: &Asker,
    ) -> Result<Vec<AskedPoint>, CompanyError> {
        let Some(asked) = questions.bonds() else {
            return Ok(Vec::new());
        };
        let at = texts.at;
        let sides = self.sides_of(texts.github, at.pr, &asked.name)?;
        if sides.is_empty() {
            return Ok(sides);
        }
        let log = AnswerLog::of(self.store, at.task_id, at.pr)?;
        let points = log.open_to((&self.session.id, asker.act), sides);
        let put = log.sides_put(&self.session.id, at.sha);
        if points.is_empty() || put == Some(&points) {
            return Ok(points);
        }
        let row = RowBody::SidesPut {
            role: asker.role.clone(),
            points: points.clone(),
        };
        let row = self.row(at, row);
        self.store.write(|write| {
            write.add_answers(at.task_id, slice::from_ref(&row), "sides-put")
        })?;
        Ok(points)
    }

    /// What the verdict `asked` says that it compared of the other sides that were put to its reviewer. One that none was
    /// put to before is refused with those there are.
    pub(crate) fn weighed_sides<G: GitHub>(
        &self,
        texts: &mut HeadTexts<'_, G>,
        asked: &Judgment<'_>,
        questions: &Questions,
        asker: &Asker,
    ) -> Result<Part, CompanyError> {
        let (at, mut part): (AskedAt<'_>, Part) = (texts.at, Part::default());
        let mut given = asked.typed.map_or(&[][..], |typed| typed.bonds());
        let log = AnswerLog::of(self.store, at.task_id, at.pr)?;
        let put = log.sides_put(&self.session.id, at.sha).cloned();
        if put.is_none() && !given.is_empty() {
            part.said = "no other side was put to you at this head before, so no answer about one is recorded\n".to_owned();
            given = &[];
        }
        let points = match put {
            Some(points) => points,
            None => self.put_sides(texts, questions, asker)?,
        };
        let Some(settings) = questions.bonds().filter(|_| !points.is_empty()) else {
            return Ok(part);
        };
        let mut answers: IndexMap<usize, SideAnswered> = IndexMap::new();
        for given in given {
            for number in &given.bonds {
                let named = Numbered {
                    what: "bond",
                    number: *number,
                    finding: given.finding,
                };
                let answer = named.among(&points, asked).and_then(|point| {
                    let now = Asks::words(&point.place, &settings.text);
                    named.still(given.asks.as_deref(), &now)?;
                    let compared = GivenGrounds::Cannot(given.compared.clone());
                    let grounds = texts.grounds(&named, &compared)?;
                    self.clean(&grounds.to_string())?;
                    Ok(point.compared(&settings.name, grounds, given.finding))
                });
                part.takes(&mut answers, *number, answer);
            }
        }
        let open = log.open_to((&self.session.id, asker.act), points.clone());
        let numbered = (1..).zip(&points);
        let compared = numbered
            .filter(|(number, point)| {
                answers.contains_key(number) || !open.contains(point)
            })
            .map(|(number, _)| number)
            .collect();
        // A verdict given anew with the same file repeats its answers.
        let before = log.sides_answered((&self.session.id, asker.act));
        let new = answers.into_values();
        let answers: Vec<SideAnswered> =
            new.filter(|answer| !before.contains(&answer)).collect();
        if !answers.is_empty() {
            let compared = RowBody::SidesAnswered {
                role: asker.role.clone(),
                act: asker.act,
                answers,
            };
            part.rows.push(self.row(at, compared));
        }
        let left = ToCompare {
            points,
            compared,
            text: &settings.text,
        };
        let count = left.open().count();
        part.open = (count > 0).then(|| Open {
            what: format!("{count} other side(s) of the change"),
            list: left.to_string(),
        });
        Ok(part)
    }
}
