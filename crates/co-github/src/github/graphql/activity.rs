//! Who said what on a PR, and when its author pushed.

use serde::Deserialize;

use crate::github::{
    company_approval::CompanyApproval,
    graphql::{
        Author,
        Count,
        Fragment,
        Named,
        Nodes,
        PR_BATCH,
    },
    login::{
        FirstLine,
        Login,
    },
    pull_request::{
        Activity,
        Association,
        Note,
    },
    stamp::Stamp,
};

/// One PR of `activity.graphql`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ActivityRaw {
    author: Option<Author>,
    author_association: Association,
    commits: Nodes<CommitNode>,
    comments: Nodes<CommentRaw>,
    reviews: Nodes<ReviewRaw>,
}

#[derive(Debug, Deserialize)]
struct CommitNode {
    commit: CommitRaw,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CommitRaw {
    committed_date: Stamp,
    url: String,
    message: String,
    author: Option<GitActor>,
    parents: Count,
}

#[derive(Debug, Deserialize)]
pub(crate) struct GitActor {
    user: Option<Named>,
}

impl GitActor {
    /// The account GitHub ties it to.
    pub(crate) fn account(self) -> Option<Login> {
        self.user
            .map(|user| user.login)
            .filter(|login| !login.is_empty())
    }
}

/// A comment on a PR's conversation.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CommentRaw {
    author: Option<Author>,
    author_association: Association,
    created_at: Stamp,
    last_edited_at: Option<Stamp>,
    url: String,
    body: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReviewRaw {
    author: Option<Author>,
    author_association: Association,
    submitted_at: Option<Stamp>,
    last_edited_at: Option<Stamp>,
    url: String,
    body: String,
    comments: Count,
}

impl Fragment for ActivityRaw {
    const NAME: &'static str = "Activity";
    const TEXT: &'static str = include_str!("../../../graphql/activity.graphql");
    const BATCH: usize = PR_BATCH;

    fn whole(&self) -> bool {
        let comments = self
            .comments
            .nodes
            .iter()
            .map(|c| (c.author.as_ref(), c.author_association));
        let reviews = self
            .reviews
            .nodes
            .iter()
            .map(|r| (r.author.as_ref(), r.author_association));
        let mut posts = comments
            .chain(reviews)
            .chain([(self.author.as_ref(), self.author_association)]);
        posts.all(|(author, association)| Author::tied(author, association))
    }
}

/// A comment or a review as a note reads it.
pub(crate) struct Post {
    pub(crate) author: Option<Author>,
    pub(crate) association: Association,
    pub(crate) at: Stamp,
    pub(crate) edited: Option<Stamp>,
    pub(crate) url: String,
    pub(crate) says: bool,
    pub(crate) body: String,
}

impl From<Post> for Note {
    /// A post by its author, as one of the repo's people or not.
    fn from(post: Post) -> Self {
        let author = post.author.unwrap_or_else(Author::ghost);
        let agent = CompanyApproval::of(&author.login, &post.body).is_some()
            || FirstLine::of(&post.body).signs(&author.login);
        Self {
            bot: author.bot(),
            author: author.login,
            at: post.at.0,
            edited: post.edited.map(|stamp| stamp.0),
            url: post.url,
            says: post.says,
            agent,
            member: post.association.inside(),
            commit: false,
            text: post.body,
        }
    }
}

impl From<CommentRaw> for Note {
    /// A comment says something when its text is not blank.
    fn from(comment: CommentRaw) -> Self {
        Note::from(Post {
            says: !comment.body.trim().is_empty(),
            author: comment.author,
            association: comment.author_association,
            at: comment.created_at,
            edited: comment.last_edited_at,
            url: comment.url,
            body: comment.body,
        })
    }
}

impl From<ActivityRaw> for Activity {
    /// A merge of main keeps the PR mergeable and answers nothing: a push is a one-parent commit. Agents commit as the
    /// owner or the App; a commit GitHub ties to another account is that person's note. Only someone with write access
    /// pushes to our branches; the branch of a PR someone else opened is theirs, so its commits are as much one of the
    /// repo's people's as its opener is.
    fn from(raw: ActivityRaw) -> Self {
        let opener = raw.author.map_or_else(Login::ghost, |a| a.login);
        let member = opener.looked_after() || raw.author_association.inside();
        let mut own = Vec::new();
        let mut foreign = Vec::new();
        for c in raw.commits.nodes.into_iter().map(|n| n.commit) {
            if c.parents.total_count != 1 {
                continue;
            }
            match c.author.and_then(GitActor::account) {
                Some(login) if !login.is_owner() && !login.is_app() => {
                    foreign.push(Note {
                        author: login,
                        at: c.committed_date.0,
                        edited: None,
                        url: c.url,
                        bot: false,
                        says: true,
                        agent: false,
                        member,
                        commit: true,
                        text: c.message,
                    })
                }
                _ => own.push(c.committed_date),
            }
        }
        let mut notes: Vec<Note> =
            raw.comments.nodes.into_iter().map(Note::from).collect();
        notes.extend(raw.reviews.nodes.into_iter().filter_map(|r| {
            Some(Note::from(Post {
                says: !r.body.trim().is_empty() || r.comments.total_count > 0,
                author: r.author,
                association: r.author_association,
                at: r.submitted_at?,
                edited: r.last_edited_at,
                url: r.url,
                body: r.body,
            }))
        }));
        notes.append(&mut foreign);
        notes.sort_by_key(|n| n.at);
        Self {
            pushed: own.into_iter().max().map(|s| s.0),
            notes,
            opener,
        }
    }
}
