//! What an author answers before a pull request is open to its reviewers.

use co_github::GitHub;
use co_github::github::pull_request::PullRequest;
use co_store::store::ReadStore;
use co_store::task::Tasks as _;

use super::{AskedAt, AskedHead, AskedOfAuthor, HeadTexts, Standing};
use crate::company::{Company, CompanyError};

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// The open task on which the caller works in `repo`, or in any repository without one; none where no question is on.
    pub fn asked_in(&self, repo: Option<&str>) -> Result<Option<String>, CompanyError> {
        if !self.asks_authors()? {
            return Ok(None);
        }
        let listing = self.store.as_ref().tasks()?;
        let works = |repos: &[String]| repo.is_none_or(|repo| repos.iter().any(|one| one.eq_ignore_ascii_case(repo)));
        let mut open = listing.tasks.iter().filter(|task| task.open());
        let task = open.find(|task| task.member_of(&self.session).is_some() && works(&task.repos));
        Ok(task.map(|task| task.id.clone()))
    }

    /// Why `pr` stays a draft: no open task links it, or its author has questions at its head to answer. None once each
    /// is answered; those past the limit hold nothing back.
    pub fn stays_draft(&self, github: &impl GitHub, pr: &PullRequest) -> Result<Option<String>, CompanyError> {
        let Some(questions) = self.questions_asked()? else {
            return Ok(None);
        };
        let link = &pr.reference;
        let listing = self.store.as_ref().tasks()?;
        let mut open = listing.tasks.iter().filter(|task| task.open());
        let Some(task) = open.find(|task| task.prs.contains_key(link)) else {
            return Ok(Some(format!(
                "no open task links {link}, so nobody asked its author anything: `co pr link <task> {link} --row <row>` \
                 does"
            )));
        };
        let at = AskedAt {
            task_id: &task.id,
            pr: link,
            sha: &pr.head_sha,
        };
        let head = self.head_now(&mut HeadTexts::new(github, at), &questions)?;
        let waits = |head: &AskedHead| {
            let open = head.questions(|standing| *standing == Standing::Open);
            open.iter().any(|question| !head.is_later(question))
        };
        Ok(head.filter(waits).map(|head| {
            let asked = AskedOfAuthor {
                task_id: at.task_id,
                pr: at.pr,
                questions: &questions,
                head: &head,
                all: false,
            };
            format!("its author answers these first.\n{asked}")
        }))
    }
}
