//! What the page hears of a company that calls each role otherwise.

use std::error::Error;

use co_core::{
    Build,
    company::Settings,
    daemon::Serves as _,
};
use co_fixtures::renamed::{
    CALLED,
    Renamed,
};
use co_page::look::Looks;

/// The suite runs this again as a program of the renamed company. Break: leave the names out of the look, or answer each
/// by itself.
#[test]
fn the_look_says_what_each_role_is_called() -> Result<(), Box<dyn Error>> {
    if Settings::sample() {
        return Ok(Renamed::open()?
            .passes(&["renamed::the_look_says_what_each_role_is_called"])?);
    }
    let build = Build::compiled();
    let names = Looks { build }.serve(())?.names;
    let called = CALLED.map(|(key, name)| (key.to_owned(), name.to_owned()));
    assert_eq!(names, called.into());
    Ok(())
}
