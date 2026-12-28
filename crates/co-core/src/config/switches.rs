//! What a settings file switches, told by the type that it is read into.

/// Where a switch of the settings stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SwitchPosition {
    /// It does nothing.
    Off,
    /// It says what it sees, and nothing waits for that.
    Told,
    /// It does all it can.
    On,
}

impl From<bool> for SwitchPosition {
    fn from(is_on: bool) -> SwitchPosition {
        match is_on {
            true => SwitchPosition::On,
            false => SwitchPosition::Off,
        }
    }
}

/// Each switch of a file by its key, with the tables before it and a dot between them, and where it stands.
pub type Positions = Vec<(String, SwitchPosition)>;

/// Settings that switch features. Whoever implements it takes the type apart field by field, without `..`: a new field
/// compiles only once somebody has said whether it is a switch.
pub trait Switches {
    /// Where each switch stands. One that the file leaves out, with its table or alone, stands as the program takes it then.
    fn switches(&self) -> Positions;
}
