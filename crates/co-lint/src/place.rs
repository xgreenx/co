//! A place in the source, and what a type would do there.

use std::fmt;

/// A function that a type would make safer or easier to find.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    /// The line of the function's name.
    pub line: usize,
    /// The function.
    pub function: String,
    /// What was found there.
    pub finding: Finding,
}

/// What a function's parameters show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Finding {
    /// Two neighbours of one plain type stand for values of two other types.
    Swap {
        /// The two parameters.
        names: [String; 2],
        /// The type both are written with.
        written: String,
        /// The types their values have elsewhere.
        types: [String; 2],
    },
    /// Three or more neighbours are numbers of one type.
    Numbers {
        /// The parameters.
        names: Vec<String>,
        /// The type each is written with.
        written: String,
    },
    /// A free function takes a type of its own crate first.
    Method {
        /// The type.
        of: String,
    },
    /// Several free functions of the file take a type of another crate of the repository first.
    Methods {
        /// The type.
        of: String,
    },
}

impl Place {
    /// Whether `other` is the same finding, wherever in the file it stands.
    pub fn same(&self, other: &Place) -> bool {
        self.function == other.function && self.finding == other.finding
    }
}

impl fmt::Display for Place {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let function = &self.function;
        match &self.finding {
            Finding::Swap {
                names: [first, second],
                written,
                types: [one, two],
            } => write!(
                f,
                "`{function}({first}, {second}: {written})`: a caller can swap the two and it compiles; elsewhere they \
                 are `{one}` and `{two}`"
            ),
            Finding::Numbers { names, written } => write!(
                f,
                "`{function}({}: {written})`: a caller can mix these numbers up and it compiles; a struct would name \
                 them",
                names.join(", ")
            ),
            Finding::Method { of } => write!(f, "`{function}(&{of}, …)`: a method of `{of}`"),
            Finding::Methods { of } => write!(
                f,
                "`{function}(&{of}, …)`: other functions here take `{of}` first too; one trait would hold them"
            ),
        }
    }
}
