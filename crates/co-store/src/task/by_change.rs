//! What a task holds of each change, found by either of its names.

use std::collections::BTreeMap;

use co_core::{
    ChangeId,
    ChangeName,
    NamesChange,
    PullRequestRef,
};
use indexmap::{
    IndexMap,
    map,
};

/// One value for each change, under its first name: its number, or for a pull request that shows no numbered change its
/// link. A look by the link of one that does finds the value of its number.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ByChange<V> {
    held: IndexMap<ChangeName, V>,
    numbers: BTreeMap<PullRequestRef, ChangeId>,
}

impl<V> Default for ByChange<V> {
    fn default() -> Self {
        ByChange {
            held: IndexMap::new(),
            numbers: BTreeMap::new(),
        }
    }
}

impl<V> ByChange<V> {
    /// The number of the change that `link` shows from now on is `number`. What was held of the link becomes the number's,
    /// which keeps what it has of its own.
    pub(crate) fn shows(&mut self, link: &PullRequestRef, number: ChangeId) {
        if let Some((at, _, value)) = self.held.shift_remove_full(link)
            && !self.held.contains_key(&ChangeName::from(number))
        {
            self.held.shift_insert(at, number.into(), value);
        }
        self.numbers.insert(link.clone(), number);
    }

    fn number(&self, change: &impl NamesChange) -> Option<ChangeName> {
        if self.numbers.is_empty() {
            return None;
        }
        let name = change.name();
        let number = self.numbers.get(name.pull_request()?)?;
        Some((*number).into())
    }

    /// What is held of `change`.
    pub fn get(&self, change: &impl NamesChange) -> Option<&V> {
        match self.number(change) {
            Some(number) => self.held.get(&number),
            None => self.held.get(change),
        }
    }

    /// The same, to change it.
    pub fn get_mut(&mut self, change: &impl NamesChange) -> Option<&mut V> {
        match self.number(change) {
            Some(number) => self.held.get_mut(&number),
            None => self.held.get_mut(change),
        }
    }

    /// What is held, in the order it came, each under the first name of its change. The pull request that shows one is told
    /// by [`super::Task::shown_by`].
    pub fn iter(&self) -> map::Iter<'_, ChangeName, V> {
        self.held.iter()
    }

    /// The first names of the changes that anything is held of.
    pub fn keys(&self) -> map::Keys<'_, ChangeName, V> {
        self.held.keys()
    }

    /// What is held of each change.
    pub fn values(&self) -> map::Values<'_, ChangeName, V> {
        self.held.values()
    }

    /// Of how many changes anything is held.
    pub fn len(&self) -> usize {
        self.held.len()
    }

    /// Whether nothing is held of any.
    pub fn is_empty(&self) -> bool {
        self.held.is_empty()
    }

    /// The place of the change with that first name.
    pub(crate) fn place(&self, first: &ChangeName) -> Option<usize> {
        self.held.get_index_of(first)
    }

    /// Holds `value` of the change with that first name, in place of what was held.
    pub(crate) fn insert(&mut self, first: ChangeName, value: V) -> Option<V> {
        self.held.insert(first, value)
    }

    /// What is held of the change with that first name, to change it.
    pub(crate) fn entry(&mut self, first: ChangeName) -> map::Entry<'_, ChangeName, V> {
        self.held.entry(first)
    }

    /// Holds nothing more of the change with that first name; the others keep their order.
    pub(crate) fn remove(&mut self, first: &impl NamesChange) -> Option<V> {
        self.held.shift_remove(first)
    }

    /// Whether anything is held of `change`.
    pub fn contains_key(&self, change: &impl NamesChange) -> bool {
        self.get(change).is_some()
    }
}

impl<'h, V> IntoIterator for &'h ByChange<V> {
    type Item = (&'h ChangeName, &'h V);
    type IntoIter = map::Iter<'h, ChangeName, V>;

    fn into_iter(self) -> Self::IntoIter {
        self.held.iter()
    }
}
