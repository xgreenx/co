//! Role cards and their pinned exports: the catalog of roles in `build/roles.toml`, each on its `docs/org.md`
//! position; the personality exports and task pins a checkout serves; and the agent files and briefs composed from
//! them.

mod catalog;
mod compose;
mod members;
mod personality;
mod pins;
mod serve;
mod templates;
mod work;

pub use catalog::{
    Catalog,
    CatalogError,
    MODELS,
    Pin,
    Position,
    Read,
    Role,
    Section,
};
pub use compose::{
    AGENTS,
    Compose,
    Member,
    Reviewer,
};
pub use members::{
    Members,
    Pins,
};
pub use personality::{
    Checkout,
    EXPORT,
    KEEP,
    PROMPTS,
    Personality,
    PersonalityError,
    STAMP,
    Version,
};
pub use pins::{
    Change,
    Committed,
    PinStateError,
    PinStates,
    TaskPin,
};
pub use serve::{
    Lay,
    Pass,
    Roles,
    Served,
};
pub use templates::{
    Part,
    Templates,
};
pub use work::{
    Folder,
    Folders,
    WorkError,
};
