//! What the owner's page may read of the answer to a press or a word.

use std::sync::Arc;

use co_core::{
    Refusal,
    Repo,
};
use co_github::Act;
use co_shown::{
    Line,
    PageScreen,
    Screens,
};

use super::routes::Became;
use crate::{
    button::list::ListItem,
    messages::{
        mailroom::Mailroom,
        room::Room,
    },
    msg::traffic::Works,
    word::{
        Asked,
        Worded,
    },
};

/// What stands in place of a reason that may not leave.
const NO_REASON: &str = "The reason is hidden on this page. The manager can see it.";
/// What stands in place of a word's sentence that may not leave.
const NO_SENTENCE: &str = "The sentence is hidden on this page. The manager can see it.";

/// Where each answer gets its judge.
#[derive(Clone)]
pub struct Judges {
    /// The judge of what the page shows.
    pub screens: Arc<dyn Screens>,
    /// The tasks' repositories.
    pub works: Arc<dyn Works>,
}

impl Judges {
    /// The judge as it stands now. What the owner pressed is taken by then, so one that does not read stops no press: it
    /// lets no text pass.
    pub(crate) fn now(&self, room: &Room) -> Judge {
        let judge = self.read(room);
        let judge = judge.inspect_err(
            |error| tracing::error!(%error, "a press is answered without its texts"),
        );
        Judge(judge.ok())
    }

    /// The judge as it stands now, with the repositories that a bare `#7` may mean.
    pub(crate) fn read(
        &self,
        room: &Room,
    ) -> Result<(Arc<PageScreen>, Vec<Repo>), Refusal> {
        let screen = self.screens.screen()?;
        let mut repos: Vec<Repo> = self.works.repos()?.into_values().flatten().collect();
        repos.extend(room.read(|mailroom: &Mailroom| {
            let items = mailroom
                .awaited_items()
                .filter_map(|item| item.button.as_ref());
            let acts = items.chain(mailroom.lists().flat_map(|kept| &kept.acts));
            acts.map(Act::repo).cloned().collect::<Vec<_>>()
        }));
        Ok((screen, repos))
    }
}

/// The judge of one answer, with the repositories that a bare `#7` in it may mean; none where it does not read.
pub(crate) struct Judge(Option<(Arc<PageScreen>, Vec<Repo>)>);

impl Judge {
    /// Whether the page may show `texts`, all those of one record.
    fn shows(&self, texts: &[&str]) -> bool {
        match &self.0 {
            None => texts.is_empty(),
            Some((screen, repos)) => {
                let passes = |text: &&str| Line::whole(text, screen, repos).is_ok();
                !screen.names(texts.iter().copied(), repos) && texts.iter().all(passes)
            }
        }
    }

    /// `text`, or `instead` where the page may not show it.
    fn text(&self, text: String, instead: &str) -> String {
        match self.shows(&[&text]) {
            true => text,
            false => instead.to_owned(),
        }
    }

    /// `became` as the page may read it. None where a button's stand holds what may not leave: the owner's list says by
    /// its own rules where that stands.
    pub(crate) fn passes(&self, became: Became) -> Option<Became> {
        let shown = match &became {
            Became::One(stand) => self.shows(&stand.texts()),
            Became::List(list) => list.items.iter().all(|item| self.shows(&item.texts())),
            Became::Word(_)
            | Became::Freeing { .. }
            | Became::Measuring { .. }
            | Became::Docker { .. }
            | Became::SelfMerge { .. }
            | Became::Seen { .. } => true,
        };
        shown.then(|| match became {
            Became::Word(word) => Became::Word(self.word(word)),
            Became::One(_)
            | Became::List(_)
            | Became::Freeing { .. }
            | Became::Measuring { .. }
            | Became::Docker { .. }
            | Became::SelfMerge { .. }
            | Became::Seen { .. } => became,
        })
    }

    /// `word` as the page may read it.
    pub(crate) fn word(&self, word: Worded) -> Worded {
        match word {
            Worded::Ask(Asked { sentence, mark }) => Worded::Ask(Asked {
                sentence: self.text(sentence, NO_SENTENCE),
                mark,
            }),
            Worded::Said {
                id,
                sentence,
                undoable,
            } => Worded::Said {
                id,
                sentence: self.text(sentence, NO_SENTENCE),
                undoable,
            },
            Worded::Refused(why) => Worded::Refused(self.text(why, NO_REASON)),
        }
    }
}

impl ListItem {
    /// Each text of it.
    fn texts(&self) -> Vec<&str> {
        let mut texts = self.stand.texts();
        texts.push(&self.words);
        texts
    }
}
