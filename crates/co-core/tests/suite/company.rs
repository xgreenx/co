//! The company's settings, as its file gives them.

use std::path::Path;

use co_core::company::Settings;

/// The settings of the example company, with `from` replaced by `to`.
fn settings(from: &str, to: &str) -> Settings {
    let sample = include_str!("../../../co-fixtures/build/company.toml");
    let changed = sample.replacen(from, to, 1);
    assert_ne!(changed, sample, "the sample holds no {from:?}");
    let read = Settings::read(Path::new("company.toml"), &changed);
    read.unwrap_or_else(|error| panic!("{error}"))
}

/// Breaks: demand a repository; take a name from the folder on the disk; or keep what no repository's name may hold.
#[test]
fn a_company_without_a_repository_is_called_by_its_checkout_s_folder() {
    let named = settings("sample = true", "sample = false");
    assert!(named.remote);
    assert_eq!(named.repository, "ada/company");

    let gone = "repository = \"ada/company\"\n";
    let alone = settings(gone, "");
    assert!(!alone.remote);
    assert_eq!(alone.repository, "local/company");
    assert_eq!(alone.public_repositories, named.public_repositories);

    let text = include_str!("../../../co-fixtures/build/company.toml");
    let spaced = text.replacen(gone, "", 1).replacen(
        "checkout = \"company\"",
        "checkout = \"work/our shop/\"",
        1,
    );
    let spaced = Settings::read(Path::new("company.toml"), &spaced);
    let spaced = spaced.unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(spaced.repository, "local/our-shop");
}
