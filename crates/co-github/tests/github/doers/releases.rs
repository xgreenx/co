//! A release's publication.

use std::collections::BTreeMap;

use co_core::company::OWNER_LOGIN;
use co_fixtures::github::{
    Answer,
    ScriptedGh,
};
use co_github::{
    Act,
    Acting,
    Seen,
};

use super::{
    Company,
    HEAD,
    OTHER,
    before,
    commit,
    doer,
};
use crate::{
    repo,
    sha,
};

fn publish() -> Act {
    Act::PublishRelease {
        repo: repo("acme/site"),
        release: 9,
        tag: "v1.4.0".into(),
        head: sha(HEAD),
        title: "Spring".into(),
        prerelease: false,
        text: "Seeds by weight.".into(),
        files: BTreeMap::from([("site.tar.gz".to_owned(), "sha256:aa".to_owned())]),
    }
}

/// The release titled `title`, a draft or not, with one file of `digest`.
fn release(title: &str, draft: bool, digest: &str) -> Answer {
    Answer::ok(format!(
        r#"{{"tag_name":"v1.4.0","target_commitish":"main","name":"{title}","body":"Seeds by weight.","draft":{draft},
            "prerelease":false,"assets":[{{"name":"site.tar.gz","digest":"{digest}"}}]}}"#
    ))
}

/// Break: publish the draft as it stands, and what changed since the read goes out.
#[test]
fn a_release_goes_out_as_it_was_read() {
    let (draft, out) = (
        release("Spring", true, "sha256:aa"),
        release("Spring", false, "sha256:aa"),
    );
    let script =
        ScriptedGh::new(&[draft, commit(HEAD), Answer::ok("{}"), out, commit(HEAD)]);
    let company = Company::new(script.gh());
    let seen = company
        .doers()
        .start(&publish(), &doer("owner"), &before(&OWNER_LOGIN));
    let done = Seen::Done {
        link: Some("https://github.com/acme/site/releases/tag/v1.4.0".into()),
        by: None,
    };
    assert_eq!(seen, done);
    let body = format!(
        r#"{{"tag_name":"v1.4.0","target_commitish":"{HEAD}","name":"Spring","prerelease":false,"body":"Seeds by weight.","draft":false,"make_latest":"true"}}"#
    );
    assert_eq!(script.body(3), body);
}

/// Break: compare the files, the title or the tag's commit at the press alone.
#[test]
fn a_draft_that_changed_is_not_published() {
    for (draft, tag) in [
        (release("Spring", true, "sha256:bb"), HEAD),
        (release("Summer", true, "sha256:aa"), HEAD),
        (release("Spring", true, "sha256:aa"), OTHER),
    ] {
        let script = ScriptedGh::new(&[draft, commit(tag)]);
        let company = Company::new(script.gh());
        let seen =
            company
                .doers()
                .start(&publish(), &doer("owner"), &before(&OWNER_LOGIN));
        assert!(matches!(seen, Seen::NotDone { .. }), "{seen:?}");
        assert_eq!(script.writes(), 0);
    }
}

/// Break: call every published release done.
#[test]
fn a_release_that_went_out_with_another_file_is_not_done() {
    let script = ScriptedGh::new(&[release("Spring", false, "sha256:bb"), commit(HEAD)]);
    let company = Company::new(script.gh());
    let seen = company
        .doers()
        .seen(&publish(), &before(&OWNER_LOGIN), None);
    assert!(matches!(seen, Seen::NotDone { .. }), "{seen:?}");
}
