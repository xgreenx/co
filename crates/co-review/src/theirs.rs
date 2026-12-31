//! A request that a person of its repository opened gets a task whose whole work is its review.

use co_core::{
    Assigned,
    Created,
    Pinned,
    PrCoworkers,
    PrLinked,
    PullRequestRef,
    Refusal,
    TEAM_LEAD,
};
use co_store::task::{
    Task,
    Tasks as _,
};

use crate::{
    company::{
        Company,
        CompanyError,
    },
    step::Seen,
};

/// A request that a person of its repository opened.
#[derive(Clone, Copy, Debug)]
pub struct TheirRequest<'r> {
    /// Its link.
    pub pr: &'r PullRequestRef,
    /// Its title, in its author's words.
    pub title: &'r str,
    /// The login of its author.
    pub author: &'r str,
}

impl TheirRequest<'_> {
    /// The most characters of its title that the task's has.
    const TITLE: usize = 100;

    /// The title of its task: one line, whatever its author wrote.
    fn names(&self) -> String {
        let words: Vec<&str> = self.title.split_whitespace().collect();
        let line = words.join(" ");
        let shown: String = line
            .chars()
            .filter(|sign| !sign.is_control())
            .take(Self::TITLE)
            .collect();
        format!("Review: {shown}")
    }
}

impl Company<'_> {
    /// Opens the task of `theirs`, led by `lead`, with the pin of `standing`, the task of the reviews. It links the request with its
    /// author, as a coworker's, and has no row: the reviews that the request needs are all its work. All of it is one write, so two
    /// events make one task. None where an open task links the request already.
    pub fn review_theirs(
        &mut self,
        theirs: &TheirRequest<'_>,
        (standing, lead): (&str, &str),
    ) -> Result<Option<Task>, CompanyError> {
        let TheirRequest { pr, author, .. } = theirs;
        let store = self.store;
        store.write(|write| {
            let listing = write.tasks()?;
            let mut open = listing.tasks.iter().filter(|task| task.open());
            if open.any(|task| task.prs.contains_key(*pr)) {
                return Ok(None);
            }
            let Some(commit) = write.load(standing)?.pin else {
                return Err(Refusal::new(format!(
                    "{standing} has no pin, which the task of {pr} would take"
                ))
                .into());
            };
            // Its author's words are no reason to leave the request unread.
            let named = theirs.names();
            let title = match self.clean(&named) {
                Ok(()) => named,
                Err(_) => format!("Review: {pr}"),
            };
            let created = Created {
                title,
                repos: vec![pr.repo.to_string()],
                differs: None,
            };
            let goal = format!(
                "Each role that the files of {pr} need reviews it, and {author}, who opened it, reads all that was found."
            );
            let build = self.build;
            let id = write.create(created, &goal, self.writer(), build)?.id;
            let staff = self.staff()?;
            let name = staff.by_session(lead).map(|member| member.name.to_string());
            let leads = Assigned {
                role: TEAM_LEAD.to_owned(),
                member: lead.to_owned(),
                name: name.unwrap_or_default(),
                repo: None,
                reviews: String::new(),
            };
            let linked = PrLinked {
                url: (*pr).clone().into(),
                author: (*author).to_owned(),
            };
            let coworkers = PrCoworkers { url: (*pr).clone() };
            for body in [
                Pinned { commit }.into(),
                leads.into(),
                linked.into(),
                coworkers.into(),
            ] {
                self.append(write, &id, body, None)?;
            }
            Ok(Some(self.advanced(write, &id, &Seen::default())?))
        })
    }
}
