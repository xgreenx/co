//! What is held for each of many things, in the order of their ids.

/// A `T` for each id. Nearly every new id is the highest so far, so it goes to the end, and the list takes little more
/// room than what it holds.
#[derive(Clone, Debug)]
pub struct ById<I, T>(Vec<(I, T)>);

impl<I, T> Default for ById<I, T> {
    fn default() -> ById<I, T> {
        ById(Vec::new())
    }
}

impl<I: Copy + Ord, T> ById<I, T> {
    fn place(&self, id: I) -> Result<usize, usize> {
        match self.0.last() {
            Some((last, _)) if *last >= id => {
                self.0.binary_search_by_key(&id, |(id, _)| *id)
            }
            _ => Err(self.0.len()),
        }
    }

    fn insert(&mut self, place: usize, id: I, value: T) {
        if self.0.len() == self.0.capacity() {
            // A list that doubles would hold a room for each id a second time.
            self.0.reserve_exact(self.0.len() / 16 + 4);
        }
        self.0.insert(place, (id, value));
    }

    /// Holds `value` for `id`, in place of what it held before.
    pub fn put(&mut self, id: I, value: T) {
        match self.place(id) {
            Ok(place) => self.0[place].1 = value,
            Err(place) => self.insert(place, id, value),
        }
    }

    /// What it holds for `id`, to change; the default of `T` from now on where it held nothing.
    pub fn or_default(&mut self, id: I) -> &mut T
    where
        T: Default,
    {
        let place = self.place(id).unwrap_or_else(|place| {
            self.insert(place, id, T::default());
            place
        });
        &mut self.0[place].1
    }

    /// What it holds for `id`.
    pub fn get(&self, id: I) -> Option<&T> {
        self.place(id).ok().map(|place| &self.0[place].1)
    }

    /// Whether it holds anything for `id`.
    pub fn holds(&self, id: I) -> bool {
        self.place(id).is_ok()
    }

    /// The ids it holds something for, in their order.
    pub fn ids(&self) -> impl Iterator<Item = I> {
        self.0.iter().map(|(id, _)| *id)
    }
}
