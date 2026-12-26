//! Tests that a piece of a program asks once for many things, not for one after the other.
//!
//! A test runs the piece over a few things and over many, and counts what it asks for: queries, calls over HTTP, files,
//! programs, whatever the project names in an enum of its own. A [`Line`] says which of them may grow with the size, by
//! how much and why. The growth it names is exact, so a mend lowers its number too.
//!
//! ```
//! use co_growth::{Counter, Grows, Line, Sizes};
//!
//! #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
//! enum What {
//!     Calls,
//!     Files,
//! }
//!
//! const PRICES: Line<What> = Line {
//!     of: "prices",
//!     first: &[
//!         Grows { what: What::Calls, each: 0, why: "one call for all prices" },
//!         Grows { what: What::Files, each: 1, why: "each shop has its own file" },
//!     ],
//!     again: &[Grows { what: What::Calls, each: 0, why: "a price may have changed" }],
//! };
//!
//! /// Asks for the prices of `shops` shops; keeps the files that it read.
//! fn prices(counter: &Counter<What>, shops: usize, kept: &mut bool) {
//!     counter.add(What::Calls, 1);
//!     if !*kept {
//!         counter.add(What::Files, shops as u64);
//!     }
//!     *kept = true;
//! }
//!
//! let counter = Counter::default();
//! let sizes = Sizes::default();
//! // At each size, the first run and a repeat.
//! let [few, many] = [sizes.few, sizes.many].map(|shops| {
//!     let mut kept = false;
//!     [(); 2].map(|()| {
//!         prices(&counter, shops, &mut kept);
//!         counter.take()
//!     })
//! });
//! PRICES.holds(sizes, &few, &many);
//! ```
//!
//! **What is counted where:**
//! - **Calls over HTTP:** in the server that the test stands in for the real one, by [`Counter::add`]. It sees each call,
//!   whatever client the program has.
//! - **Queries that sqlx sends to Postgres:** by `Counter::queries`, with the feature `sqlx`. Those of SQLite are not heard.
//! - **Files and programs:** by [`Counter::add`] in the one place where the program reads or starts them.

#![deny(dead_code)]
#![deny(missing_docs)]

mod counter;
mod line;
#[cfg(feature = "sqlx")]
mod queries;

pub use counter::{
    Counter,
    Counts,
};
pub use line::{
    Grows,
    Line,
    Sizes,
};
#[cfg(feature = "sqlx")]
pub use queries::Counting;
