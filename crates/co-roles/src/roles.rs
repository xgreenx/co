//! Role cards and their pinned exports: the catalog of roles in `build/roles.toml`, each on its `docs/org.md`
//! position; the personality exports and task pins a checkout serves; the agent files and briefs composed from them;
//! and the company's role lessons.

mod catalog;
mod compose;
mod lessons;
mod members;
mod personality;
mod pins;
mod serve;
mod templates;
mod work;

pub use catalog::{Catalog, CatalogError, MODELS, Pin, Position, Read, Role, Section};
pub use compose::{AGENTS, Compose, Member, Reviewer};
pub use lessons::{ALL, Bullets, FOLDER, LESSONS_HEADING, Lesson, Lessons, Misshapen, rules};
pub use members::{Members, Pins};
pub use personality::{Checkout, EXPORT, KEEP, Lock, PROMPTS, Personality, PersonalityError, STAMP};
pub use pins::{Committed, PinStateError, PinStates, TaskPin};
pub use serve::{Pass, Roles, Served};
pub use templates::{Part, Templates};
pub use work::{Folder, WorkError};
