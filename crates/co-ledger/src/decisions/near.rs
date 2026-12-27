//! The decisions that hold nearest to a text.

use crate::terms::Terms;

use super::{
    Held,
    Holding,
};

impl<'l> Holding<'l> {
    /// At most `count` of its own that hold and share words with `text`, best first.
    pub fn near(&self, text: &str, count: usize) -> Vec<Held<'l>> {
        let own = self.own.iter().map(|held| {
            let decision = held.decision;
            let words = Terms::of(&format!("{} {}", decision.settles, decision.words));
            (decision.id, *held, words)
        });
        let near = Terms::of(text).nearest(own).into_iter();
        near.map(|(_, held)| held).take(count).collect()
    }
}
