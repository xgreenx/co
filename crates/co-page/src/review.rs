//! `page.review`: the chat of a reviewer's session since they took a seat, as the page before `page.work` asks for it.

use std::sync::Arc;

use co_core::{
    At,
    Refusal,
    daemon::{
        Route,
        Serves,
    },
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::work::{
    self,
    ChatLine,
    OfReview,
    Work,
    Works,
};

/// `page.review`: the chat of one reviewer for one request.
pub struct ReviewRoute;

impl Route for ReviewRoute {
    const NAME: &'static str = "page.review";
    type Ask = OfReview;
    type Answer = Review;
    const WRITES: bool = false;
}

/// What the page shows of a review.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Review {
    /// The chat.
    Chat(Chat),
    /// Nobody of that name has the seat: the verdict is in, or the seat went on.
    Over,
    /// The chat is never shown, for one of the reasons of [`work::Why`].
    NotShown,
}

/// A reviewer's chat, the oldest line first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chat {
    /// Since when they have the seat.
    pub since: At,
    /// Its newest lines, at most [`work::WorkRoute::MOST`].
    pub lines: Vec<ChatLine>,
    /// Whether there are earlier ones: more than an answer holds, or some before the session last began with nothing said.
    pub more: bool,
    /// How many lines of the session could not be read.
    pub broken: usize,
}

impl From<Work> for Review {
    fn from(work: Work) -> Review {
        match work {
            Work::Chat(work::Chat {
                since: Some(since),
                lines,
                more,
                broken,
                ..
            }) => Review::Chat(Chat {
                since,
                lines,
                more,
                broken,
            }),
            Work::Over => Review::Over,
            Work::Chat(_) | Work::Nobody | Work::NotShown(_) => Review::NotShown,
        }
    }
}

/// The `page.review` route's handler.
pub struct Reviews(pub Arc<Works>);

impl Serves for Reviews {
    type Route = ReviewRoute;
    type Error = Refusal;

    fn serve(&self, ask: OfReview) -> Result<Review, Refusal> {
        self.0.work(&work::Ask::Review(ask)).map(Review::from)
    }
}
