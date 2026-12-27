//! The order of a pressed list: whose turn it is, what starts an item, and what stops the list or lets it go on.
//!
//! It reads nothing and starts nothing. Its caller reads an item from GitHub, asks here whether its act may start, keeps
//! the list and only then starts the act, so that no act runs whose press is not written down.

use co_core::At;

use crate::{
    awaited::CHANGED,
    button::{
        Act,
        Press,
        Ready,
        Stand,
        Told as _,
        list::{
            ListItem,
            ListStand,
            Pick,
            PressedList,
        },
    },
};

/// What became of an act that was started.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum News {
    /// It runs, on this page of GitHub.
    Runs {
        /// The page.
        link: String,
    },
    /// Its run waits for somebody's approval, on this page of GitHub.
    Waits {
        /// The page.
        link: String,
    },
    /// It is done.
    Done {
        /// The page on GitHub that shows it.
        link: String,
    },
    /// It failed.
    Failed {
        /// What GitHub answered.
        why: String,
        /// The page on GitHub that shows it, where there is one.
        link: Option<String>,
        /// What a press would do now; none where it can't be pressed again. [`PressedList::go_on`] asks the item as it
        /// is read then, not this.
        next: Option<Ready>,
    },
    /// Nothing says what became of it.
    Unanswered {
        /// The page on GitHub to look at.
        link: String,
    },
}

impl News {
    /// Where its item stands with this news; `pressed` is when it was pressed, `at` is now.
    fn stand(self, pressed: At, at: At) -> Stand {
        match self {
            News::Runs { link } | News::Waits { link } => Stand::Pressed {
                at: pressed,
                link: Some(link),
                waits: None,
            },
            News::Done { link } => Stand::Done { at, link },
            News::Failed { why, link, next } => Stand::Failed {
                at,
                why,
                link,
                next,
            },
            News::Unanswered { link } => Stand::Unanswered { at: pressed, link },
        }
    }
}

/// Why a list does not go the way it was asked to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum NotNow {
    /// It did not stop at this item.
    #[error("the list did not stop at item {0}")]
    NotStoppedAt(u32),
    /// The item was started and may still run, or have run.
    #[error("item {0} was started already, so it is not started again")]
    Started(u32),
    /// The item can't be pressed, or its button does something else since.
    #[error("item {0} {CHANGED}")]
    Changed(u32),
    /// None of the list runs any more.
    #[error("the list has ended")]
    Ended,
    /// It is not the item's turn.
    #[error("it is not the turn of item {0}")]
    NotItsTurn(u32),
    /// The item does not run.
    #[error("item {0} does not run")]
    NotRunning(u32),
}

impl ListItem {
    /// Whether its turn has not come, or its act has not started at it.
    pub fn is_waiting(&self) -> bool {
        matches!(self.stand, Stand::Listed { .. })
    }
}

impl PressedList {
    /// The list of `items`, each with what its button does, under the number `list` and pressed at the moment `at`: its
    /// first item is next.
    pub fn of(
        list: u32,
        at: At,
        items: impl IntoIterator<Item = (Pick, Act)>,
    ) -> PressedList {
        let items = items
            .into_iter()
            .map(|(Pick { item, mark }, act)| ListItem {
                item,
                words: act.words().to_owned(),
                mark,
                stand: Stand::Listed { list },
            });
        let mut pressed = PressedList {
            list,
            at,
            stand: ListStand::Ended { at },
            items: items.collect(),
        };
        pressed.advance(at);
        pressed
    }

    /// The item whose turn it is, while the list runs: `listed` until its act starts, then `pressed`.
    pub fn turn(&self) -> Option<&ListItem> {
        match self.stand {
            ListStand::Runs { item } => self.item(item),
            ListStand::Stopped { .. } | ListStand::Ended { .. } => None,
        }
    }

    /// Whether none of it is started any more.
    pub fn is_ended(&self) -> bool {
        matches!(self.stand, ListStand::Ended { .. })
    }

    /// Whether `item` is the one it runs or stopped at.
    pub fn is_at(&self, item: u32) -> bool {
        self.stand == ListStand::Runs { item } || self.stopped(item)
    }

    /// The item `item` as it stands in it.
    pub fn item(&self, item: u32) -> Option<&ListItem> {
        self.items.iter().find(|listed| listed.item == item)
    }

    /// Its number, where `item` waits for its turn in it.
    pub fn waiting(&self, item: u32) -> Option<u32> {
        let waits = |listed: &&ListItem| listed.item == item && listed.is_waiting();
        self.items
            .iter()
            .find(waits)
            .filter(|_| !self.is_ended())
            .map(|_| self.list)
    }

    /// Whether `item` waits for its turn in it, or is the one it runs or stopped at: such an item takes no press of its
    /// own.
    pub fn holds(&self, item: u32) -> bool {
        self.is_at(item) || self.waiting(item).is_some()
    }

    /// The turn of `item`, which GitHub shows as `now`: the act to start where its button still does what was pressed. None where
    /// somebody has done it meanwhile, and the next item is on; none for any other change, and the list has stopped.
    pub fn start(
        &mut self,
        item: u32,
        now: Stand,
        at: At,
    ) -> Result<Option<Act>, NotNow> {
        let turn = self.stand == ListStand::Runs { item };
        let listed = self
            .item_mut(item)
            .filter(|listed| turn && matches!(listed.stand, Stand::Listed { .. }));
        let listed = listed.ok_or(NotNow::NotItsTurn(item))?;
        match now {
            Stand::Ready(ready) if ready.mark == listed.mark => {
                listed.stand = Stand::Pressed {
                    at,
                    link: None,
                    waits: None,
                };
                Ok(Some(ready.shown.act))
            }
            done @ Stand::Done { .. } => {
                listed.stand = done;
                self.advance(at);
                Ok(None)
            }
            changed => {
                listed.stand = changed;
                self.stand = ListStand::Stopped { at, item };
                Ok(None)
            }
        }
    }

    /// News of an act that was started, also of one that stood unanswered. The list goes on once the item it is at is done,
    /// also where it had stopped because a run waited for an approval or nothing answered; it stops at any other end.
    pub fn news(&mut self, item: u32, news: News, at: At) -> Result<(), NotNow> {
        let listed = self.item_mut(item).ok_or(NotNow::NotRunning(item))?;
        let (Stand::Pressed { at: pressed, .. } | Stand::Unanswered { at: pressed, .. }) =
            listed.stand
        else {
            return Err(NotNow::NotRunning(item));
        };
        let (runs, done) = (
            matches!(news, News::Runs { .. }),
            matches!(news, News::Done { .. }),
        );
        listed.stand = news.stand(pressed, at);
        let running = self.stand == ListStand::Runs { item };
        if !running && !self.stopped(item) {
            return Ok(()); // skipped, or the list has ended
        }
        if done {
            self.advance(at);
        } else if runs {
            self.stand = ListStand::Runs { item };
        } else if running {
            self.stand = ListStand::Stopped { at, item };
        }
        Ok(())
    }

    /// The owner's press on the item the list stopped at, which GitHub shows as `now`: the act to start.
    pub fn go_on(&mut self, press: &Press, now: Stand, at: At) -> Result<Act, NotNow> {
        let item = press.item;
        let listed = self.stopped_at(item)?;
        if matches!(
            listed.stand,
            Stand::Pressed { .. } | Stand::Unanswered { .. }
        ) {
            return Err(NotNow::Started(item));
        }
        let ready = match now {
            Stand::Ready(ready) if ready.mark == press.mark => ready,
            _ => return Err(NotNow::Changed(item)),
        };
        listed.mark = ready.mark;
        listed.words = ready.shown.words;
        listed.stand = Stand::Pressed {
            at,
            link: None,
            waits: None,
        };
        self.stand = ListStand::Runs { item };
        Ok(ready.shown.act)
    }

    /// Leaves the item the list stopped at as it stands; the next one is on.
    pub fn skip(&mut self, item: u32, at: At) -> Result<(), NotNow> {
        self.stopped_at(item)?;
        self.advance(at);
        Ok(())
    }

    /// Starts no more of it. News of what runs still changes that item.
    pub fn end(&mut self, at: At) -> Result<(), NotNow> {
        if matches!(self.stand, ListStand::Ended { .. }) {
            return Err(NotNow::Ended);
        }
        self.stand = ListStand::Ended { at };
        Ok(())
    }

    /// Whether the list stopped at `item`.
    fn stopped(&self, item: u32) -> bool {
        matches!(self.stand, ListStand::Stopped { item: here, .. } if here == item)
    }

    /// `item`, where the list stopped at it.
    fn stopped_at(&mut self, item: u32) -> Result<&mut ListItem, NotNow> {
        let stopped = self.stopped(item);
        self.item_mut(item)
            .filter(|_| stopped)
            .ok_or(NotNow::NotStoppedAt(item))
    }

    /// `item`, where it stands in the list.
    fn item_mut(&mut self, item: u32) -> Option<&mut ListItem> {
        self.items.iter_mut().find(|listed| listed.item == item)
    }

    /// The first item whose turn has not come is next; without one the list has ended.
    fn advance(&mut self, at: At) {
        let next = self
            .items
            .iter()
            .find(|listed| matches!(listed.stand, Stand::Listed { .. }));
        self.stand = match next {
            Some(next) => ListStand::Runs { item: next.item },
            None => ListStand::Ended { at },
        };
    }
}
