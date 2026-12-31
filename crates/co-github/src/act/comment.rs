//! A comment on a pull request: how the App writes it, and how it is found again where nobody heard GitHub's answer.

use co_core::PullRequestRef;
use serde::Serialize;

use crate::{
    AskAgain,
    Gh,
    GitHub as _,
    GitHubError,
    act::{
        Act,
        ActError,
        Before,
        OnGitHub,
        Ready,
        Stood,
    },
    github::{
        gh::Sign,
        pull_request::PostId,
    },
};

/// The body that writes a comment.
#[derive(Serialize)]
struct Commented<'a> {
    body: &'a str,
}

/// A comment to write.
#[derive(Clone, Copy, Debug)]
pub(crate) struct OnConversation<'a> {
    pr: &'a PullRequestRef,
    text: &'a str,
}

impl<'a> OnConversation<'a> {
    /// `act`, where it writes a comment.
    pub(crate) fn of(act: &'a Act) -> Option<OnConversation<'a>> {
        match act {
            Act::Comment { pr, text, .. } => Some(OnConversation { pr, text }),
            _ => None,
        }
    }

    /// Whether `text`, as GitHub gives it, is this one: it keeps neither the blank end of a comment nor each of its line ends.
    fn is(self, text: &str) -> bool {
        let own = self.text.trim().lines().map(str::trim_end);
        text.trim().lines().map(str::trim_end).eq(own)
    }
}

impl OnGitHub for OnConversation<'_> {
    fn before(
        &self,
        github: &Gh,
        _: AskAgain,
        before: Before,
    ) -> Result<Before, ActError> {
        let there = github.conversation(self.pr)?;
        let newest = there
            .iter()
            .filter_map(|note| PostId::comment(&note.url))
            .max();
        Ok(Before { newest, ..before })
    }

    fn stood(
        &self,
        github: &Gh,
        before: &Before,
        _: Option<&str>,
    ) -> Result<Stood, GitHubError> {
        let there = github.conversation(self.pr)?;
        let given = there.into_iter().find(|note| {
            let is_new = PostId::comment(&note.url)
                .is_some_and(|id| before.newest.is_none_or(|newest| id > newest));
            is_new && before.names(&note.author.to_string()) && self.is(&note.text)
        });
        Ok(match given {
            Some(note) => Stood::Done {
                link: note.url,
                by: Some(note.author.to_string()),
            },
            None => Stood::Waits(None),
        })
    }

    fn send(
        &self,
        github: &Gh,
        _: AskAgain,
        sign: Sign<'_>,
        _: Ready<'_>,
    ) -> Result<Option<String>, GitHubError> {
        let route = format!("repos/{}/issues/{}/comments", self.pr.repo, self.pr.number);
        let body = Commented { body: self.text };
        github.write("POST", &route, &body, sign).map(|_| None)
    }
}
