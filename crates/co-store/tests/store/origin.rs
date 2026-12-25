//! The company's repository as its settings name it, against the address the checkout's `origin` gives.

use co_store::origin::{Origin, OriginError};

/// Break: compare the addresses letter for letter, and a checkout cloned over SSH, or with `.git` left off, is refused.
#[test]
fn each_way_git_writes_the_same_repository_on_github_passes() {
    let company = Origin::at("https://github.com/owner/company.git");
    for named in [
        "https://github.com/owner/company.git",
        "https://github.com/owner/company",
        "https://github.com/Owner/Company/",
        "git@github.com:owner/company.git",
        "ssh://git@github.com/owner/company.git\n",
    ] {
        assert_eq!(
            company.checked(named).ok(),
            Some("https://github.com/owner/company.git"),
            "{named}"
        );
    }
}

/// Break: compare by the name alone, or let a public repository through, and the store's commits go to it.
#[test]
fn another_repository_is_refused_naming_both() {
    let company = Origin::at("https://github.com/owner/company.git");
    for named in [
        "https://github.com/owner/program.git",
        "https://github.com/other/company.git",
        "https://gitlab.com/owner/company.git",
        "/a/folder/company.git",
    ] {
        let refused = company.checked(named);
        let Err(OriginError::Elsewhere { named: said, address }) = &refused else {
            panic!("{named}: {refused:?}")
        };
        assert_eq!(
            (said.as_str(), address.as_str()),
            (named, "https://github.com/owner/company.git")
        );
    }
}
