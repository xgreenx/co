//! What the compiler says of a crate, as our clippy leaves it in files, and what it does not tell of.

mod unseen;

pub use co_facts::flow::{
    Beside,
    Block,
    Body,
    Call,
    CrateFacts,
    Draft,
    End,
    Inside,
    Kind,
    LeftOut,
    Local,
    Makes,
    Name,
    Place,
    Spot,
    Step,
    Type,
    Unread,
    Value,
    Variant,
    Write,
};
pub(crate) use co_facts::flow::{
    Index,
    Lists,
};
pub use unseen::{
    Unseen,
    Why,
};
