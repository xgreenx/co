//! Several buttons that were pressed at once, as the page shows how far they came.

use co_core::{At, Held, Line};
use co_messages::button::Act;
use co_messages::button::list::{ListItem, ListStand};
use co_messages::messages::lists::KeptList;
use co_messages::msg::buttons::LastStand;
use serde::{Deserialize, Serialize};

use super::button::WaitingStand;
use crate::reader::Reader;

/// A pressed list, as the page shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaitingList {
    /// Its number.
    pub list: u32,
    /// When it was pressed.
    pub at: At,
    /// How far it came.
    pub stand: ListStand,
    /// Its items, in the order they run.
    pub items: Vec<WaitingTurn>,
}

/// An item of a pressed list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaitingTurn {
    /// Its number on the owner's list.
    pub item: u32,
    /// The words of its button.
    pub words: Line,
    /// Where it stands. The one the list stopped at says what a press would do now.
    pub stand: WaitingStand,
}

impl Reader {
    /// `kept` as the page shows it. `now` tells where the button of an item stands that is still on the owner's list.
    pub(super) fn pressed<'s>(
        &self,
        kept: &KeptList,
        now: impl Fn(u32) -> Option<&'s LastStand>,
    ) -> Result<WaitingList, Held> {
        let list = &kept.list;
        let turn = |(listed, act): (&ListItem, &Act)| {
            let anew = match list.stand {
                ListStand::Stopped { item, .. } if item == listed.item => now(item),
                ListStand::Stopped { .. } | ListStand::Runs { .. } | ListStand::Ended { .. } => None,
            };
            let stand = match anew {
                Some(LastStand::Read(stand)) => stand,
                Some(LastStand::Unread) | None => &listed.stand,
            };
            let repos = [act.repo().clone()];
            self.nameless([listed.words.as_str()].into_iter().chain(stand.texts()), &repos)?;
            Ok(WaitingTurn {
                item: listed.item,
                words: self.shows(&listed.words, &repos)?,
                stand: self.stand(&LastStand::Read(stand.clone()), act, &repos)?,
            })
        };
        let items = list.items.iter().zip(&kept.acts).map(turn);
        Ok(WaitingList {
            list: list.list,
            at: list.at,
            stand: list.stand,
            items: items.collect::<Result<_, _>>()?,
        })
    }
}
