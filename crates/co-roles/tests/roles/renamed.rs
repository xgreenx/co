//! What a company reads that calls each role otherwise.

use std::error::Error;

use co_core::company::Settings;
use co_fixtures::renamed::Renamed;
use co_store::called::called;

/// The suite runs these again as a program of the renamed company, where a role's key left in a sentence is no longer
/// the word they expect. Break: write `manager` in one of the sentences.
#[test]
fn each_sentence_names_a_role_as_the_company_does() -> Result<(), Box<dyn Error>> {
    match Settings::sample() {
        true => Renamed::open()?.passes(&[
            "personality::hook_tells_the_session_and_removes_a_stale_export_when_the_pin_cannot_be_fetched",
            "personality::a_symlinked_export_folder_is_refused_and_its_target_untouched",
            "renamed::each_sentence_names_a_role_as_the_company_does",
        ])?,
        false => assert_eq!(called("manager").to_string(), "chef"),
    }
    Ok(())
}
