//! What stands in front of a program that starts under a lock.

/// What a start of a program begins with; nothing for one that no lock holds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StartLead {
    /// The words in front of the program.
    pub words: Vec<String>,
    /// The variables it starts with besides its own.
    pub vars: Vec<(String, String)>,
}
