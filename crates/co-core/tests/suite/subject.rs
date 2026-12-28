//! A repository's name parses only as `owner/name` and prints lowercase; a text links one pull request, or none that
//! can be told; a subject is a PR, a release, a push or the route.

use std::collections::HashSet;

use co_core::{
    ChangeName,
    PullRequestRef,
    Repo,
    Sha,
    Subject,
};
use indexmap::IndexMap;

/// `owner/name` in any case reads, and prints lowercase.
#[test]
fn a_repo_reads_lowercase() {
    let repo: Repo = "Acme/Site".parse().expect("a repo");
    assert_eq!(repo.to_string(), "acme/site");
    assert_eq!((repo.owner(), repo.name()), ("acme", "site"));
    assert_eq!(repo, "acme/site".parse().expect("a repo"));
}

/// Breaks: match an account by its case; take the beginning of one for it; or let the hash of a repository differ from
/// that of its text, by which a map finds it.
#[test]
fn a_repo_is_found_by_its_text_and_by_its_account() {
    let repo: Repo = "Acme/Infra".parse().expect("a repository");
    assert!(repo.is_of("ACME") && !repo.is_of("ac") && !repo.is_of("infra"));
    assert!(HashSet::from([repo]).contains("acme/infra"));
}

/// A sha names a file of the caches and a part of GitHub's routes: only 40 hex digits read, and print in lowercase.
#[test]
fn a_sha_is_forty_hex_digits() {
    let sha: Sha = "ABCDEF0123".repeat(4).parse().expect("a sha");
    assert_eq!(sha.as_str(), "abcdef0123".repeat(4));
    let forty = format!("../{}", "a".repeat(37));
    for text in [
        "",
        "abc",
        "../../../escaped",
        &forty,
        &"a".repeat(41),
        &"g".repeat(40),
    ] {
        assert!(text.parse::<Sha>().is_err(), "{text:?}");
    }
}

/// Any other spelling gh or GitHub may read as some repo is refused.
#[test]
fn another_spelling_of_a_repo_is_refused() {
    for text in [
        "https://github.com/o/r",
        "github.com/o/r",
        "git@github.com:o/r",
        "o/r.git",
        "o/r.GIT",
        "{owner}/{repo}",
        "../r",
        "o/..",
        "./r",
        "o/.",
        "o",
        "o/r/x",
        "",
    ] {
        assert!(text.parse::<Repo>().is_err(), "{text:?}");
    }
}

/// Break: take the first link of a text that links two, and an ask about both reads as one about the first.
#[test]
fn a_text_that_links_one_pull_request_names_it() {
    let one = "https://github.com/acme/site/pull/12";
    for text in [
        one.to_owned(),
        format!("Review {one}, please."),
        format!("{one} is ready: see {one}/files"),
        format!("{one} (https://github.com/Acme/Site/pull/12)"),
        format!("{one}, for https://github.com/acme/site/issues/7"),
    ] {
        let named = PullRequestRef::sole_link(&text).map(|pr| pr.to_string());
        assert_eq!(named.as_deref(), Some(one), "{text:?}");
    }
    for text in [
        String::new(),
        "PR 12 is ready".to_owned(),
        format!("{one} and https://github.com/acme/site/pull/123"),
        format!("{one} and https://github.com/acme/infra/pull/12"),
    ] {
        assert_eq!(PullRequestRef::sole_link(&text), None, "{text:?}");
    }
}

#[test]
fn each_subject_reads_and_prints_as_written() {
    for text in [
        "C-0001",
        "https://github.com/acme/site/pull/12",
        "release:acme/site@v1.2.0",
        "push:acme/site@dev-1/fix",
        "route",
    ] {
        let subject: Subject = text.parse().unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(subject.to_string(), text);
    }
}

/// Breaks: take a number without its four digits, or a link of anything but a pull request, for a change; or hash the name
/// otherwise than the link that it holds, and a map keyed by names finds nothing by a link.
#[test]
fn a_change_is_named_by_its_number_or_its_pull_request() {
    let link = "https://github.com/acme/site/pull/12";
    let pr: PullRequestRef = link.parse().expect("a link");
    let names = ["C-0001", link].map(|text| {
        let name: ChangeName = text.parse().expect("a change");
        assert_eq!(name.to_string(), text);
        name
    });
    assert_eq!(
        names.each_ref().map(ChangeName::pull_request),
        [None, Some(&pr)]
    );
    let places: IndexMap<ChangeName, usize> = names.into_iter().zip(0..).collect();
    assert_eq!(places.get(&pr), Some(&1));
    for text in [
        "C-1",
        "N-0001",
        "12",
        "https://github.com/acme/site/issues/12",
    ] {
        assert!(text.parse::<ChangeName>().is_err(), "{text:?}");
    }
}

/// Break: name the PR link alone, and a release without its tag is told to be a PR's link.
#[test]
fn a_text_that_is_no_subject_is_refused_with_each_form() {
    for text in ["release:acme/site", "push:acme/site.git@x", "12", ""] {
        let refused = text.parse::<Subject>().expect_err(text).to_string();
        for form in [
            "C-<n>",
            "/pull/<n>",
            "release:<owner>/<repo>@<tag>",
            "push:<owner>/<repo>@<branch>",
            "route",
        ] {
            assert!(refused.contains(form), "{refused}");
        }
    }
    let refused = "release:o/r@v1"
        .parse::<PullRequestRef>()
        .expect_err("no PR")
        .to_string();
    assert!(!refused.contains("<tag>"), "{refused}");
}

/// Break: read the pattern without its start, and another host's address names a repository on GitHub.
#[test]
fn only_an_address_on_github_names_a_remotes_repository() {
    let company: Repo = "ada/company".parse().expect("a repo");
    for url in [
        "https://notgithub.com/ada/company.git",
        "https://git.example/github.com/ada/company.git",
        "https://git.example?@github.com/ada/company.git",
        "https://github.com.git.example/ada/company.git",
        "git@git.example:github.com/ada/company.git",
        "git@my-github.com:ada/company.git",
        "/srv/github.com/ada/company",
        "https://github.com/ada/..",
    ] {
        assert_eq!(Repo::of_remote(url), None, "{url}");
    }
    for url in [
        "https://github.com/Ada/Company.git",
        "https://someone@github.com/ada/company/",
        "http://github.com/ada/company",
        "git://github.com/ada/company.git",
        "ssh://git@github.com/ada/company.git",
        "ssh://git@github.com:22/ada/company",
        "git@github.com:ada/company.git",
        "github.com:ada/company\n",
    ] {
        assert_eq!(Repo::of_remote(url).as_ref(), Some(&company), "{url}");
    }
}
