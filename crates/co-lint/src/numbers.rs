//! Numbers of one type side by side, which no compiler and no check tells apart.

use crate::place::{Finding, Place};
use crate::rust_file::RustFile;

/// How many neighbours make a place.
const MANY: usize = 3;

impl RustFile {
    /// The functions that take three or more numbers of one type side by side.
    pub fn numbers(&self) -> Vec<Place> {
        let mut places = Vec::new();
        for function in &self.functions {
            let runs = function
                .parameters
                .chunk_by(|one, next| one.is_named_number() && next.is_named_number() && one.written == next.written);
            for run in runs.filter(|run| run.len() >= MANY) {
                places.extend(run[0].written.clone().map(|written| Place {
                    line: function.line,
                    function: function.name.clone(),
                    finding: Finding::Numbers {
                        names: run.iter().map(|one| one.name.clone()).collect(),
                        written,
                    },
                }));
            }
        }
        places
    }
}
