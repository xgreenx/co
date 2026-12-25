//! What the daemon holds for each of many messages, in the order of their ids.

use super::record::MessageId;

/// A `T` for each message, found by its id. Nearly every message logged has the highest id so far, so it goes to the
/// end, and the list takes little more room than what it holds.
#[derive(Clone, Debug)]
pub(crate) struct ById<T>(Vec<(MessageId, T)>);

impl<T> Default for ById<T> {
    fn default() -> ById<T> {
        ById(Vec::new())
    }
}

impl<T> ById<T> {
    fn place(&self, id: MessageId) -> Result<usize, usize> {
        match self.0.last() {
            Some((last, _)) if *last >= id => self.0.binary_search_by_key(&id, |(id, _)| *id),
            _ => Err(self.0.len()),
        }
    }

    /// Holds `value` for `id`, in place of what it held before.
    pub(crate) fn put(&mut self, id: MessageId, value: T) {
        match self.place(id) {
            Ok(place) => self.0[place].1 = value,
            Err(place) => {
                if self.0.len() == self.0.capacity() {
                    // A list that doubles would hold a room for each message a second time.
                    self.0.reserve_exact(self.0.len() / 16 + 4);
                }
                self.0.insert(place, (id, value));
            }
        }
    }

    /// What it holds for `id`.
    pub(crate) fn get(&self, id: MessageId) -> Option<&T> {
        self.place(id).ok().map(|place| &self.0[place].1)
    }

    /// Whether it holds anything for `id`.
    pub(crate) fn holds(&self, id: MessageId) -> bool {
        self.place(id).is_ok()
    }

    /// The messages it holds something for, by their ids' order.
    pub(crate) fn ids(&self) -> impl Iterator<Item = MessageId> {
        self.0.iter().map(|(id, _)| *id)
    }
}
