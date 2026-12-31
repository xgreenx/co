//! What a caller asks of the machine.

use std::io::{
    BufRead,
    Read as _,
};

use sha2::{
    Digest as _,
    Sha256,
};

use super::{
    ServerError,
    place::Place,
};
use crate::away::{
    Asks,
    Order,
};

/// The most bytes of an order.
const MOST: u64 = 16 << 20;

impl Order {
    /// The one that comes by `from`, as one line.
    pub(crate) fn read(from: &mut impl BufRead) -> Result<Order, ServerError> {
        let refused = |why: String| ServerError::Refused(why);
        let mut line = String::new();
        from.by_ref()
            .take(MOST)
            .read_line(&mut line)
            .map_err(ServerError::Caller)?;
        if !line.ends_with('\n') {
            return Err(ServerError::Left);
        }
        let order: Order = serde_json::from_str(&line)
            .map_err(|error| refused(format!("the order does not read: {error}")))?;
        // Beside the owners stands the folder of the lints, whose name begins with a dot.
        let owner = order.repo.as_str().split('/').next().unwrap_or_default();
        if owner.contains('.') {
            return Err(refused(format!("no name of a repository: {}", order.repo)));
        }
        let is_empty = matches!(&order.asks, Asks::Run { words, .. } if words.is_empty());
        if order.branch.is_empty() || is_empty {
            return Err(refused(
                "the order names no branch or no command".to_owned(),
            ));
        }
        Ok(order)
    }

    /// The name of its branch as a folder has it: with a word of its own where a sign had to go, or where what stands beside
    /// another branch's folder has that name.
    pub(crate) fn line(&self) -> String {
        let stays = |byte: u8| byte.is_ascii_alphanumeric() || b"._-".contains(&byte);
        let signs = self.branch.bytes().map(|byte| match stays(byte) {
            true => char::from(byte),
            false => '_',
        });
        let mut name: String = signs.collect();
        if name != self.branch || Place::is_beside(&name) {
            let digest = Sha256::digest(&self.branch);
            let word = digest.iter().take(4).map(|byte| format!("{byte:02x}"));
            name = format!("{name}-{}", word.collect::<String>());
        }
        if name.starts_with('.') {
            name.insert(0, '_');
        }
        name
    }
}
