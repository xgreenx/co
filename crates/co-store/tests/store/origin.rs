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

/// A setting that changes only the way to the same repository, as a user's way of signing in does, stands; the longest
/// rewrite is the one git takes.
/// Breaks: refuse every rewrite that begins the address, or take the first match in place of the longest.
#[test]
fn a_rewrite_that_leads_to_the_same_repository_passes() {
    let company = Origin::at("https://github.com/owner/company.git");
    let settings = "url.git@github.com:.pushinsteadof\nhttps://github.com/\0\
                    url./elsewhere/.pushinsteadof\nhttps://\0\
                    url.ssh://git@github.com/.insteadof\nhttps://github.com/owner/\0";
    assert_eq!(
        company.unrewritten(settings).ok(),
        Some("https://github.com/owner/company.git")
    );
}

/// A setting in any scope that leads to another repository is refused, naming it and where it leads.
/// Breaks: look at the repository's own settings alone, as a user's `--global` would pass; or compare the repository
/// alone, and plain `http` carries the token unencrypted.
#[test]
fn a_rewrite_that_leads_elsewhere_is_refused_naming_where() {
    let company = Origin::at("https://github.com/owner/company.git");
    for (settings, key, to) in [
        (
            "url.https://github.com/other/.insteadof\nhttps://github.com/owner/\0",
            "url.https://github.com/other/.insteadof",
            "https://github.com/other/company.git",
        ),
        (
            "url.http://github.com/.pushinsteadof\nhttps://github.com/\0",
            "url.http://github.com/.pushinsteadof",
            "http://github.com/owner/company.git",
        ),
        (
            "remote.https://github.com/owner/company.git.url\n/a/folder.git\0",
            "remote.https://github.com/owner/company.git.url",
            "/a/folder.git",
        ),
    ] {
        let refused = company.unrewritten(settings);
        let Err(OriginError::Rewritten { key: said, to: led, .. }) = &refused else {
            panic!("{settings}: {refused:?}")
        };
        assert_eq!((said.as_str(), led.as_str()), (key, to));
    }
}
