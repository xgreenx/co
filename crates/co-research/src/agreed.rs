//! The manager's yes to a round above a limit.

use std::{
    fs,
    io,
};

use co_core::{
    IfThere as _,
    Replace as _,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    Price,
    Research,
    ResearchError,
};

/// What the manager said yes to: one round, up to a price. The round after it asks anew.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Agreed {
    /// The round's number.
    pub round: usize,
    /// The most it may cost, in dollars at list price.
    pub dollars: f64,
}

impl Research {
    /// The file of the yes.
    const AGREED: &str = "agreed.json";

    /// Keeps the manager's yes to its next round, up to `dollars`.
    pub fn agree(&self, dollars: f64) -> Result<Agreed, ResearchError> {
        let agreed = Agreed {
            round: self.next()?,
            dollars,
        };
        let file = self.folder().join(Research::AGREED);
        serde_json::to_vec_pretty(&agreed)
            .map_err(io::Error::from)
            .and_then(|text| file.replace_with(&text))
            .map_err(ResearchError::unread(&file))?;
        Ok(agreed)
    }

    /// Whether the manager said yes to its next round at `price`.
    pub fn agreed(&self, price: &Price) -> Result<bool, ResearchError> {
        let file = self.folder().join(Research::AGREED);
        let text = fs::read(&file).if_there();
        let Some(text) = text.map_err(ResearchError::unread(&file))? else {
            return Ok(false);
        };
        let agreed: Agreed = serde_json::from_slice(&text)
            .map_err(|error| ResearchError::unread(&file)(error.into()))?;
        Ok(agreed.round == self.next()? && price.round <= agreed.dollars)
    }

    /// The number of its next round.
    fn next(&self) -> Result<usize, ResearchError> {
        Ok(self.rounds()?.len() + 1)
    }
}
