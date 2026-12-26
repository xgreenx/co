//! The lists of buttons the owner pressed, as the log holds them: how far each came, and what its managers are told.

use co_core::{
    At,
    Lenient,
};
use co_github::Act;
use serde::{
    Deserialize,
    Deserializer,
    Serialize,
};

use crate::{
    button::{
        Grade,
        Stand,
        list::{
            ListStand,
            PressedList,
        },
    },
    door::Browser,
    messages::presses::PressedAct,
    queue::HeldPr,
};

/// A pressed list, with what its later turns need.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeptList {
    /// How far it came.
    pub list: PressedList,
    /// The browser that sent the press, or the last one that let it go on.
    pub browser: Browser,
    /// What the press on it counts for.
    #[serde(default, skip_serializing_if = "Grade::is_full")]
    pub grade: Grade,
    /// When the owner last let it go on after it stopped; none for a list that never did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub went_on: Option<At>,
    /// The managers who added its items, by their addresses.
    pub by: Vec<String>,
    /// What each item's button does, in the list's order: an item somebody else did is off the owner's list by its turn.
    pub acts: Vec<Act>,
}

/// A line of the log: a list as it stands after a step.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListLine {
    /// The list's number.
    pub n: u32,
    /// When.
    pub at: At,
    /// All of it; none for one this co can't read, which another one wrote: nothing more of that one starts.
    #[serde(
        default,
        deserialize_with = "ListLine::known",
        skip_serializing_if = "Option::is_none"
    )]
    pub kept: Option<KeptList>,
}

impl ListLine {
    /// `kept` as this co knows it.
    fn known<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<KeptList>, D::Error> {
        Lenient::deserialize(deserializer).map(Lenient::into_option)
    }
}

impl KeptList {
    /// When the owner last said that it runs: by its press, or by letting it go on.
    pub(crate) fn said_at(&self) -> At {
        self.went_on.unwrap_or(self.list.at)
    }

    /// What the button of `item` does.
    pub(crate) fn act(&self, item: u32) -> Option<&Act> {
        let place = self
            .list
            .items
            .iter()
            .position(|listed| listed.item == item)?;
        self.acts.get(place)
    }

    /// The list with what `press` shows now; none where that changes nothing of it.
    pub(crate) fn heard(&self, press: &PressedAct, at: At) -> Option<KeptList> {
        let mut heard = self.clone();
        heard.list.news(press.step.n, press.news()?, at).ok()?;
        (heard != *self).then_some(heard)
    }

    /// What its managers are told as it comes here from `before`: that it stopped, or that it ended, with where each item
    /// stands.
    pub(crate) fn told(&self, before: &KeptList) -> Option<String> {
        let number = self.list.list;
        let same = self.list.stand == before.list.stand;
        let head = match self.list.stand {
            ListStand::Runs { .. } => return None,
            // What it stopped at may end meanwhile.
            ListStand::Stopped { item, .. }
                if same && self.list.item(item) == before.list.item(item) =>
            {
                return None
            }
            ListStand::Stopped { item, .. } => {
                format!("The owner's list {number} stopped at item {item}:")
            }
            ListStand::Ended { .. } if same => return None,
            ListStand::Ended { .. } => format!("The owner's list {number} ended:"),
        };
        let items = self.list.items.iter().map(|listed| {
            let stands = match &listed.stand {
                Stand::Done { link, .. } => format!("done, {link}"),
                Stand::Failed { why, .. } => format!("failed: {why}"),
                Stand::Unanswered { link, .. } => {
                    format!("nobody can tell what became of it, {link}")
                }
                Stand::Pressed {
                    link: Some(link), ..
                } => format!("not done yet, {link}"),
                Stand::Pressed { link: None, .. } => "not done yet".to_owned(),
                Stand::Listed { .. } => "not started".to_owned(),
                Stand::Ready(_) => {
                    "not started: its button does something else since the press"
                        .to_owned()
                }
                Stand::Stopped { why } => format!("not started: {}", why.join(" ")),
                Stand::Held { by, .. } => {
                    format!("not started: {}", HeldPr::closes(by).join(" "))
                }
            };
            format!("item {}, {}: {stands}", listed.item, listed.words)
        });
        Some(
            std::iter::once(head)
                .chain(items)
                .collect::<Vec<_>>()
                .join("\n"),
        )
    }
}
