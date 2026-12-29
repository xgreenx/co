//! `TestLanguage`: which language the tests of a command have.

use co_core::TestLanguage;

/// Breaks: read a program with its folder, or give a language to one that runs tests of any.
#[test]
fn a_command_has_the_language_of_its_program() {
    let cases = [
        ("cargo test --workspace", Some(TestLanguage::Rust)),
        ("forge test", Some(TestLanguage::Solidity)),
        ("npm test", Some(TestLanguage::JavaScript)),
        ("./gradlew test", Some(TestLanguage::Java)),
        ("python3 test.py", Some(TestLanguage::Python)),
        ("./test.py", None),
        ("make test", None),
        ("", None),
    ];
    for (command, language) in cases {
        assert_eq!(TestLanguage::of(command), language, "{command}");
    }
}
