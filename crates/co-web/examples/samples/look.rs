//! `page.look`: how the page draws two roles.

use co_core::daemon::Serves as _;
use co_page::look::{
    Look,
    Looks,
};

use crate::{
    Company,
    MEMBERS,
    Outcome,
};

const PAGE: &str = r#"unnamed = []
[creatures]
developer = "dart"
reviewer = "eye"
[sigils]
developer = "code"
reviewer = "eye"
[orbits]
now = "Now"
"#;

pub(crate) fn sample() -> Outcome<Look> {
    let company = Company::of(&MEMBERS)?;
    company.set("roles.toml", include_str!("roles/roles.toml"))?;
    company.set("page.toml", PAGE)?;
    let route = Looks {
        build: company.build(),
    };
    Ok(route.serve(())?)
}
