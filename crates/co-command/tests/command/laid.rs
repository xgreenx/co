//! The files co lays in a company's checkout, as they work there: the launcher, git's hooks and the sandbox of the
//! application in Slack, each with the places of the company the tests' build serves.

use std::path::Path;

use co_command::laid::{
    Laid,
    Places,
};

mod launcher;
mod post_merge;
mod public_push;
#[cfg(target_os = "macos")]
mod sandbox;

/// What is laid for the company of the tests.
trait CompanyText {
    /// Its text for the company the tests' build serves.
    fn company_text(self) -> String;
}

impl CompanyText for Laid {
    fn company_text(self) -> String {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../co-fixtures");
        self.text(
            &Places::at(&fixtures, [".cargo/bin"])
                .expect("the places of the tests' company"),
        )
    }
}
