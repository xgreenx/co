//! Okapi BM25: how much a word a text holds says for it, by how few texts hold that word and how long this one is.

/// Term frequency saturation.
const K1: f64 = 1.5;
/// Length normalisation.
const B: f64 = 0.75;

/// The texts a search ranks: how many there are and how long they are on average.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Okapi {
    texts: usize,
    average: f64,
}

impl Okapi {
    /// Texts of `lengths` words.
    pub fn of(lengths: impl IntoIterator<Item = usize>) -> Okapi {
        let (texts, words) = lengths
            .into_iter()
            .fold((0, 0.0), |(texts, words), length| {
                (texts + 1, words + length as f64)
            });
        Okapi {
            texts,
            average: words / texts.max(1) as f64,
        }
    }

    /// What a word that `holding` of the texts hold adds to a text of `length` words with `count` of it.
    pub fn weight(&self, holding: usize, count: usize, length: usize) -> f64 {
        let idf =
            (1.0 + ((self.texts - holding) as f64 + 0.5) / (holding as f64 + 0.5)).ln();
        let count = count as f64;
        idf * count * (K1 + 1.0)
            / (count + K1 * (1.0 - B + B * length as f64 / self.average))
    }
}
