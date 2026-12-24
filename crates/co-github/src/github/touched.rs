//! Everybody who touched a pull request, read whole or not at all.

use co_core::{At, PullRequestRef, Sha};
use serde::Deserialize;

use crate::github::Result;
use crate::github::error::GitHubError;
use crate::github::graphql::{Author, CommentRaw, Fragment, GitActor, Post};
use crate::github::login::Login;
use crate::github::pull_request::{Association, Note};
use crate::github::reader::Reader;
use crate::github::stamp::Stamp;

/// A commit of a pull request, a merge among them.
#[derive(Clone, Debug)]
pub struct Committed {
    /// The commit.
    pub sha: Sha,
    /// When it was made.
    pub at: At,
    /// Its author's account; none where GitHub ties it to none.
    pub by: Option<Login>,
}

/// Everybody who touched a pull request.
#[derive(Clone, Debug, Default)]
pub struct Touched {
    /// Its commits, oldest first.
    pub commits: Vec<Committed>,
    /// Its comments and reviews. A review counts as edited when an inline comment of it was.
    pub notes: Vec<Note>,
}

/// A list with its length, which is more than its nodes where GitHub cut it.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Whole<T> {
    total_count: usize,
    nodes: Vec<T>,
}

impl<T> Whole<T> {
    /// Its nodes; an error where it is cut, `what` naming it.
    fn all(self, what: &str, pr: &PullRequestRef) -> Result<Vec<T>> {
        match self.nodes.len() {
            shown if shown == self.total_count => Ok(self.nodes),
            shown => Err(GitHubError::Cut {
                what: format!("{what} of {pr}"),
                shown,
                all: self.total_count,
            }),
        }
    }
}

/// One PR of `touched.graphql`.
#[derive(Debug, Deserialize)]
pub(crate) struct TouchedRaw {
    commits: Whole<CommitNode>,
    comments: Whole<CommentRaw>,
    reviews: Whole<ReviewRaw>,
}

#[derive(Debug, Deserialize)]
struct CommitNode {
    commit: CommitRaw,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CommitRaw {
    oid: Sha,
    committed_date: Stamp,
    author: Option<GitActor>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReviewRaw {
    author: Option<Author>,
    author_association: Association,
    /// None while its author has not sent it.
    submitted_at: Option<Stamp>,
    last_edited_at: Option<Stamp>,
    url: String,
    body: String,
    comments: Whole<InlineRaw>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct InlineRaw {
    last_edited_at: Option<Stamp>,
}

impl Fragment for TouchedRaw {
    const NAME: &'static str = "Touched";
    const TEXT: &'static str = include_str!("../../graphql/touched.graphql");
    const BATCH: usize = 1;
    /// The App is not told who of an organization's people hides the membership.
    const READER: Reader = Reader::Holder;
}

impl TouchedRaw {
    /// It as `pr`'s; an error where GitHub cut a list of it.
    pub(crate) fn whole(self, pr: &PullRequestRef) -> Result<Touched> {
        let commits = self.commits.all("the commits", pr)?.into_iter();
        let commits = commits.map(|CommitNode { commit }| Committed {
            sha: commit.oid,
            at: commit.committed_date.0,
            by: commit.author.and_then(GitActor::account),
        });
        let mut notes: Vec<Note> = self
            .comments
            .all("the comments", pr)?
            .into_iter()
            .map(Note::from)
            .collect();
        for review in self.reviews.all("the reviews", pr)? {
            let inline = review.comments.all("the inline comments of a review", pr)?;
            let Some(at) = review.submitted_at else {
                continue;
            };
            let edits = inline.iter().filter_map(|comment| comment.last_edited_at);
            notes.push(Note::from(Post {
                says: !review.body.trim().is_empty() || !inline.is_empty(),
                author: review.author,
                association: review.author_association,
                at,
                edited: edits.chain(review.last_edited_at).max(),
                url: review.url,
                body: review.body,
            }));
        }
        Ok(Touched {
            commits: commits.collect(),
            notes,
        })
    }
}
