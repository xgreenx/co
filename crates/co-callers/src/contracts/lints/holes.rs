//! The classic holes of a contract, each told by one run through a call.

use std::{
    collections::BTreeSet,
    fmt,
};

use crate::{
    NoPart,
    contracts::code::Limits,
};

use super::{
    code::Code,
    tree::Place,
    walk::{
        Origin,
        Picked as _,
        Seen,
    },
};

/// A classic hole.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum Hole {
    /// A call whose failure nobody sees.
    Call,
    /// A move of tokens whose refusal nobody sees.
    Transfer,
    /// Code of the caller's choice, run on the contract's own storage.
    Delegate,
    /// A contract that can end.
    End,
    /// A right that hangs on who signed the transaction.
    Signer,
    /// The value sent, counted once a round.
    Value,
    /// Tokens taken from an address that the caller names.
    Pull,
    /// Chance that whoever makes the block knows or picks.
    Chance,
    /// A hash of several texts packed side by side.
    Packed,
}

impl Hole {
    /// The functions of a token that answer with a bool, and what each takes, in solc's names.
    pub(crate) const MOVES: [(&'static str, &'static str); 2] = [
        ("transfer", "_t_address_$_t_uint256_"),
        ("transferFrom", "_t_address_$_t_address_$_t_uint256_"),
    ];
    /// The functions that move tokens from the first address they take.
    pub(crate) const PULLS: [&'static str; 2] = ["transferFrom", "safeTransferFrom"];

    /// Those of the project in what its calls do, by place.
    pub(crate) fn among<'s>(
        code: &Code<'_>,
        calls: impl IntoIterator<Item = &'s Seen>,
        limits: &Limits<'_>,
    ) -> Result<Vec<(Place, Hole, String)>, NoPart> {
        let mut holes = BTreeSet::new();
        for call in calls {
            limits.hold(0)?;
            // What a check compares with the caller is the caller's own, or theirs to use.
            let theirs: BTreeSet<Origin> = call
                .checks
                .iter()
                .filter(|check| check.on.contains(&Origin::Caller))
                .flat_map(|check| check.on.inputs())
                .collect();
            let open = call.holes.iter().filter(|(_, hole, picked)| {
                *hole != Hole::Pull || !picked.iter().any(|one| theirs.contains(one))
            });
            holes.extend(open.map(|(place, hole, _)| (*place, *hole)));
        }
        let holes = holes.into_iter();
        holes
            .map(|(place, hole)| {
                limits.hold(0)?;
                Ok((place, hole, code.around(place)))
            })
            .collect()
    }
}

impl fmt::Display for Hole {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Hole::Call => "a call can fail and nobody sees it",
            Hole::Transfer => "a token can refuse to move and nobody sees it",
            Hole::Delegate => "the caller picks code that runs on this contract's storage",
            Hole::End => "selfdestruct ends the contract",
            Hole::Signer => "tx.origin decides, so a contract between can act for its user",
            Hole::Value => "a loop counts msg.value once a round",
            Hole::Pull => "tokens are taken from an address that the caller names",
            Hole::Chance => "whoever makes the block knows or picks this chance",
            Hole::Packed => {
                "abi.encodePacked joins several texts of any length, so two inputs share a hash"
            }
        })
    }
}
