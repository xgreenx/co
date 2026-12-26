//! The other sides of a change's bonds put to its reviewers, and what a verdict says that it compared of them.

use std::{
    fmt,
    slice,
};

use co_core::{
    Refusal,
    RoleKey,
};
use co_github::GitHub;
use co_store::store::Store;
use indexmap::IndexMap;

use super::{
    AskedAt,
    HeadTexts,
    reviewing::{
        Asker,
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
    sets::Questions,
    verdict::Judgment,
};

/// What stands above the other sides, and how the answers are written.
const ABOVE: &str =
    "This change does one thing with each of these, and `co pr diff <link>` shows one:";
const HOW: &str = r#"Answer each by its number in the findings file of your verdict, with what you compared of both:
"bonds": [{"bond": 1, "compared": "<what>", "finding": 1}]"#;

/// The other sides that a reviewer has still to compare.
struct ToCompare<'p> {
    points: &'p [AskedPoint],
    /// The numbers of those compared.
    compared: Vec<usize>,
    /// The question about each.
    text: &'p str,
}

impl ToCompare<'_> {
    /// Those that are open, each with its number.
    fn open(&self) -> impl Iterator<Item = (usize, &AskedPoint)> {
        let all = (1..).zip(self.points);
        all.filter(|(number, _)| !self.compared.contains(number))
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
    /// as put at their newest commits; empty where none is open. A change whose other sides do not read is reviewed all
    /// the same.
    pub(crate) fn sides_open<G: GitHub>(
        &self,
        texts: &HeadTexts<'_, G>,
        questions: &Questions,
        asker: &Asker,
    ) -> String {
        let Some(asked) = questions.bonds() else {
            return String::new();
        };
        match self.put_sides(texts, questions, &asker.role) {
            Ok(points) => ToCompare {
                points: &points,
                compared: Vec::new(),
                text: &asked.text,
            }
            .to_string(),
            Err(why) => {
                tracing::warn!(%why, "co-review: the other sides of a change were not put, and its verdict waits for none");
                String::new()
            }
        }
    }

    /// The other sides that this session has not compared at their newest commits, recorded as put to it in `role`. What
    /// stands there already keeps its numbers.
    fn put_sides<G: GitHub>(
        &self,
        texts: &HeadTexts<'_, G>,
        questions: &Questions,
        role: &RoleKey,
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
        let points = log.open_to(&self.session.id, sides);
        let put = log.sides_put(&self.session.id, at.sha);
        if points.is_empty() || put == Some(&points) {
            return Ok(points);
        }
        let row = RowBody::SidesPut {
            role: role.clone(),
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
        role: &RoleKey,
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
            None => self.put_sides(texts, questions, role)?,
        };
        let Some(settings) = questions.bonds().filter(|_| !points.is_empty()) else {
            return Ok(part);
        };
        let findings = asked.typed.map_or(0, |typed| typed.tags().len());
        let mut answers: IndexMap<usize, SideAnswered> = IndexMap::new();
        for given in given {
            for number in &given.bonds {
                let named = format!("bond {number}");
                let point = number.checked_sub(1).and_then(|at| points.get(at));
                let answer = match (point, given.finding) {
                    (None, _) => Err(Refusal::new(format!(
                        "{named}: none of that number was put to you"
                    ))
                    .into()),
                    (_, Some(finding)) if !(1..=findings).contains(&finding) => {
                        Err(Refusal::new(format!(
                            "{named}: this review has no finding {finding}"
                        ))
                        .into())
                    }
                    (Some(point), finding) => texts
                        .grounds(&named, &GivenGrounds::Cannot(given.compared.clone()))
                        .and_then(|grounds| {
                            self.clean(&grounds.to_string())?;
                            Ok(point.compared(&settings.name, grounds, finding))
                        }),
                };
                match answer {
                    Ok(answer) => drop(answers.insert(*number, answer)),
                    Err(why) => part
                        .said
                        .push_str(&format!("your answer is not recorded: {why}\n")),
                }
            }
        }
        let open = log.open_to(&self.session.id, points.clone());
        let numbered = (1..).zip(&points);
        let compared = numbered
            .filter(|(number, point)| {
                answers.contains_key(number) || !open.contains(point)
            })
            .map(|(number, _)| number)
            .collect();
        // A verdict given anew with the same file repeats its answers.
        let before = log.sides_answered(&self.session.id);
        let new = answers.into_values();
        let answers: Vec<SideAnswered> =
            new.filter(|answer| !before.contains(&answer)).collect();
        if !answers.is_empty() {
            let role = role.clone();
            part.rows
                .push(self.row(at, RowBody::SidesAnswered { role, answers }));
        }
        let left = ToCompare {
            points: &points,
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
