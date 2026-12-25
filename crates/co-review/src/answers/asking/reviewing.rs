//! The questions of a reviewer's role: put to it by `co verdict` without a decision, answered with its verdict. No
//! verdict waits for an answer or is refused for one.

use std::fmt;

use co_core::{Refusal, RoleKey};
use co_github::GitHub;
use co_store::called::called;
use co_store::store::Store;
use co_store::task::Task;
use indexmap::IndexMap;

use super::pick::{Past, Picked};
use super::{AskedAt, HeadTexts};
use crate::answers::{AnswerLog, AnswerRow, Own, OwnAnswered, RowBody};
use crate::company::{Company, CompanyError};
use crate::outside::QuestionName;
use crate::scope::InScope;
use crate::sets::Questions;
use crate::verdict::Judgment;

/// How the answers are written.
const HOW: &str = r#"Answer in the findings file of your verdict, with the number of the finding an answer led to:
"own": [{"question": "<name>", "shown": "<file>:<line>", "finding": 1}, {"question": "<name>", "cannot": "<why>"}]"#;

/// A reviewer of a change that is not its author.
struct Asker {
    task: Task,
    role: RoleKey,
    /// The scopes the change is in.
    scopes: Vec<InScope>,
}

impl Company<'_, Store> {
    /// The questions of its role put to this session before its verdict on the pull request at `at`, and recorded as
    /// asked; none where the settings hold none for a reviewer.
    pub fn ask_reviewer(
        &self,
        github: &impl GitHub,
        at: AskedAt<'_>,
        on_behalf: Option<&str>,
    ) -> Result<Option<String>, CompanyError> {
        let (questions, unread) = Questions::of_approve(self.build)?;
        if let Some(why) = unread {
            return Err(why.into());
        }
        let Some(questions) = questions.filter(Questions::asks_reviewers) else {
            return Ok(None);
        };
        let Some(asker) = self.asker(&mut HeadTexts::new(github, at), &questions, on_behalf)? else {
            return Err(Refusal::new(format!(
                "you wrote {}: a reviewer is asked the questions of its role, its author by co pr link.",
                at.pr
            ))
            .into());
        };
        let mut asked = self.put(at, &questions, &asker)?;
        let role = &asker.role;
        let log = AnswerLog::of(self.store, at.task_id, at.pr)?;
        let answered = log.own(&self.session.id, at.sha);
        let fitting = !asked.is_empty();
        asked.retain(|asked| !answered.contains_key(asked.question.name));
        if fitting && asked.is_empty() {
            return Ok(Some(format!(
                "you answered each question of the {} about {} at {}; no verdict is recorded.\n",
                called(role.as_str()),
                at.pr,
                at.sha
            )));
        }
        if asked.is_empty() {
            return Ok(Some(format!(
                "no question of the {} fits {} at {}; no verdict is recorded.\n",
                called(role.as_str()),
                at.pr,
                at.sha
            )));
        }
        Ok(Some(format!(
            "{}\n{}{HOW}\nNo verdict is recorded yet.\n",
            questions.reviewer(),
            Listed(&asked)
        )))
    }

    /// The answers of the verdict `asked` to the questions of its reviewer's role: what the reviewer reads of them, and
    /// the lines that go into the record with the verdict. What can't be recorded is said.
    pub(crate) fn weigh_own(
        &self,
        github: &impl GitHub,
        asked: &Judgment<'_>,
        questions: &Questions,
    ) -> (String, Vec<AnswerRow>) {
        let own = asked.typed.map_or(&[][..], |typed| typed.own());
        if own.is_empty() && !questions.asks_reviewers() {
            return Default::default();
        }
        self.weighed_own(github, asked, questions, own).unwrap_or_else(|why| {
            let said = format!("no question of your role is asked, and no answer to one is recorded: {why}\n");
            (said, Vec::new())
        })
    }

    fn weighed_own(
        &self,
        github: &impl GitHub,
        asked: &Judgment<'_>,
        questions: &Questions,
        own: &[Own],
    ) -> Result<(String, Vec<AnswerRow>), CompanyError> {
        let (Some(pr), Some(sha)) = (asked.subject.pull_request(), asked.sha) else {
            return Ok(Default::default());
        };
        if asked.live.and_then(|live| live.at(sha)).is_none() {
            return Ok(Default::default());
        }
        let at = AskedAt {
            task_id: asked.task_id,
            pr,
            sha,
        };
        let mut texts = HeadTexts::new(github, at);
        let Some(asker) = self.asker(&mut texts, questions, asked.on_behalf)? else {
            return Ok(Default::default());
        };
        let asked_here = self.put(at, questions, &asker)?;
        let mut rows: Vec<AnswerRow> = Vec::new();
        let log = AnswerLog::of(self.store, at.task_id, pr)?;
        let before = log.own(&self.session.id, sha);
        let findings = asked.typed.map_or(0, |typed| typed.tags().len());
        let mut said = String::new();
        let mut answers: IndexMap<&QuestionName, OwnAnswered> = IndexMap::new();
        for given in own {
            match self.answered(&mut texts, given, &asked_here, findings) {
                Ok(answer) => drop(answers.insert(&given.question, answer)),
                Err(why) => said.push_str(&format!("your answer is not recorded: {why}\n")),
            }
        }
        let open: Vec<Picked<'_>> = asked_here
            .into_iter()
            .filter(|Picked { question, .. }| {
                !answers.contains_key(question.name) && !before.contains_key(question.name)
            })
            .collect();
        // A verdict given anew with the same file repeats its answers.
        let answers: Vec<OwnAnswered> = answers
            .into_values()
            .filter(|answer| before.get(&answer.question) != Some(&answer))
            .collect();
        if !answers.is_empty() {
            rows.push(self.row(
                at,
                RowBody::ReviewAnswered {
                    role: asker.role.clone(),
                    answers,
                },
            ));
        }
        if !open.is_empty() {
            said.push_str(&format!(
                "the verdict stands; {} question(s) of your role have no answer. Where one shows a fault, give the \
                 verdict anew.\n{}{HOW}\n",
                open.len(),
                Listed(&open)
            ));
        }
        Ok((said, rows))
    }

    /// The reviewer this session is of the change at `texts`; none for its author.
    fn asker<G: GitHub>(
        &self,
        texts: &mut HeadTexts<'_, G>,
        questions: &Questions,
        on_behalf: Option<&str>,
    ) -> Result<Option<Asker>, CompanyError> {
        let AskedAt { task_id, pr, sha } = texts.at;
        let reviewer = self.reviewer(pr, on_behalf)?;
        if reviewer.task.id != task_id {
            return Err(Refusal::new(format!("{pr} is of {}, not of {task_id}.", reviewer.task.id)).into());
        }
        if reviewer.task.prs.get(pr) == Some(&reviewer.member) {
            return Ok(None);
        }
        self.ask(texts, questions)?;
        let log = AnswerLog::of(self.store, task_id, pr)?;
        let scopes = match log.here(sha).and_then(|here| here.scopes.clone()) {
            Some(scopes) => scopes,
            None => texts.asked(questions, &log)?.scopes.unwrap_or_default(),
        };
        Ok(Some(Asker {
            task: reviewer.task,
            role: reviewer.role,
            scopes,
        }))
    }

    /// What this session is asked at `at` as `asker`, recorded where no line holds it yet. It is picked in the write that
    /// records it, so two reviewers at one moment are not asked the same.
    fn put<'q>(
        &self,
        at: AskedAt<'_>,
        questions: &'q Questions,
        asker: &'q Asker,
    ) -> Result<Vec<Picked<'q>>, CompanyError> {
        let Some(of_role) = questions.of_role(&asker.role, &asker.scopes) else {
            return Ok(Vec::new());
        };
        self.store.write(|write| {
            let rows = AnswerLog::rows(&*write, at.task_id)?;
            let past = Past {
                rows: &rows,
                task: &asker.task,
                role: &asker.role,
                at,
                session: &self.session.id,
            };
            let pick = past.pick(of_role);
            if pick.new {
                let names = pick.questions.iter().map(|picked| picked.question.name.clone());
                let asked = RowBody::ReviewAsked {
                    role: asker.role.clone(),
                    questions: names.collect(),
                };
                write.add_task_rows(at.task_id, &[self.row(at, asked)], "review-asked")?;
            }
            Ok(pick.questions)
        })
    }

    /// The answer `given` to one of the questions `asked`, for a review of `findings` findings.
    fn answered<G: GitHub>(
        &self,
        texts: &mut HeadTexts<'_, G>,
        given: &Own,
        asked: &[Picked<'_>],
        findings: usize,
    ) -> Result<OwnAnswered, CompanyError> {
        let question = &given.question;
        if !asked.iter().any(|asked| asked.question.name == question) {
            return Err(Refusal::new(format!("{question} is no question of your role here")).into());
        }
        if let Some(number) = given.finding.filter(|number| !(1..=findings).contains(number)) {
            return Err(Refusal::new(format!("{question}: this review has no finding {number}")).into());
        }
        let grounds = texts.grounds(question, &given.grounds)?;
        self.clean(&grounds.to_string())?;
        Ok(OwnAnswered {
            question: question.clone(),
            grounds,
            finding: given.finding,
        })
    }
}

/// Questions of a role, a line each, with what puts the change in their scopes and the finding they led to.
struct Listed<'q>(&'q [Picked<'q>]);

impl fmt::Display for Listed<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for Picked { question, led } in self.0 {
            let scopes = question.scopes.iter().map(ToString::to_string);
            let why: Vec<String> = scopes.chain(led.iter().map(ToString::to_string)).collect();
            write!(f, "- {}", question.name)?;
            if !why.is_empty() {
                write!(f, " ({})", why.join("; "))?;
            }
            writeln!(f, ": {}", question.text.trim())?;
        }
        Ok(())
    }
}
