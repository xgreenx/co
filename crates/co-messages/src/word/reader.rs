//! Whom a comment of the owner's about a task asks.

use co_store::action::Action;

/// Who reads a comment and answers it, by the piece or the task that it is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommentReader {
    /// To a piece of work: whoever works on it answers, now or once somebody takes it.
    Piece {
        /// The work on it.
        action: Action,
        /// The session of the task's team lead, who reads along; none without one.
        lead: Option<String>,
    },
    /// To the team lead of the task, or the managers.
    Member {
        /// The lead's session; none where the managers are asked.
        lead: Option<String>,
        /// Why nobody is asked at a piece.
        why: NoPiece,
    },
}

/// Why a comment asks nobody at a piece.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoPiece {
    /// It is about a task of several pieces, or of none yet.
    Epic,
    /// No plan holds the piece.
    Unplanned,
    /// The piece is over.
    Over,
    /// The task is closed.
    Closed,
    /// Whoever has the piece works in another vendor's program, which takes no row.
    OtherProgram,
}

impl NoPiece {
    /// What is told of it to who is asked; nothing for a whole task, which its lead expects.
    pub(crate) fn told(self) -> &'static str {
        match self {
            NoPiece::Epic => "",
            NoPiece::Unplanned => {
                "\nFrom co: no plan holds this piece, so you are asked."
            }
            NoPiece::Over => "\nFrom co: this piece is over, so you are asked.",
            NoPiece::Closed => "\nFrom co: this task is closed, so you are asked.",
            NoPiece::OtherProgram => {
                "\nFrom co: whoever has this piece reads no message there, so you are asked."
            }
        }
    }
}

impl CommentReader {
    /// To the managers, where it is not known who leads or works.
    pub(crate) const MANAGERS: CommentReader = CommentReader::Member {
        lead: None,
        why: NoPiece::Epic,
    };

    /// The session of the task's team lead; none without one.
    pub fn lead(&self) -> Option<&str> {
        match self {
            CommentReader::Piece { lead, .. } | CommentReader::Member { lead, .. } => {
                lead.as_deref()
            }
        }
    }
}
