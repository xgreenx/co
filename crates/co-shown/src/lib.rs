//! What the owner's page may show: the one judge of a text on its way there, the texts it let through, and `page.toml`,
//! which says what stays out, how the page looks and where it stands.

#![deny(dead_code)]
#![deny(missing_docs)]
#![deny(
    clippy::expect_used,
    clippy::panic,
    clippy::print_stderr,
    clippy::print_stdout,
    clippy::unwrap_used
)]

mod line;
mod page;
mod passage;

pub use line::{
    Held,
    Line,
};
pub use page::{
    HeaderName,
    HttpsAddress,
    Identity,
    NoPlaces,
    PageFile,
    PageList,
    PageLook,
    PageScreen,
    Places,
    Provider,
    ProxyHeaders,
    Screens,
    Shows,
    SignIn,
    Site,
    SiteError,
    SiteName,
    Speech,
    Stored,
    Unnamed,
    UnnamedError,
    VersionsReport,
};
pub use passage::Passage;
