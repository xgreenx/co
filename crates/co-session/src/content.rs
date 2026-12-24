//! What a message or an attachment of a transcript holds.

use serde::Deserialize;

/// A text, or a list of blocks, each read as a `B`.
#[derive(Deserialize)]
#[serde(untagged)]
pub enum Content<B> {
    /// The text.
    Text(String),
    /// The blocks.
    Blocks(Vec<B>),
}
