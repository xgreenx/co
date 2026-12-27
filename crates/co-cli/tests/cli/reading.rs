//! What becomes of a read of GitHub that the App gives no token for.

use std::{
    fs,
    sync::Arc,
};

use co_cli::cmd::reading::AppReads;
use co_core::Build;
use co_fixtures::logs::Warnings;
use co_github::ReadTokens as _;
use co_watch::{
    duty::Duty as _,
    ownlogin::{
        OwnLogin,
        OwnLoginTold,
        Refused,
    },
};
use jiff::Timestamp;

/// Breaks: take a missing key for a company without an App; keep the refusal from the duty or the log; or log it at each
/// read.
#[test]
fn a_missing_key_of_the_app_is_told_and_an_account_without_the_app_is_not() {
    let folder = tempfile::tempdir().expect("a build folder");
    let key = folder.path().join("app.pem");
    let app = format!(
        "id = 7\nkey = \"{}\"\n[installations]\nacme = 22\n",
        key.display()
    );
    fs::write(folder.path().join("app.toml"), app).expect("the App's settings");
    let build = Build::at(folder.path());
    let refused = Refused::logged();
    let reads = AppReads {
        app: Arc::new(build.clone()),
        build,
        refused: refused.clone(),
    };
    let (tokens, logged) = Warnings::during(|| {
        ["acme", "acme", "orbit"].map(|account| reads.token(account))
    });
    assert_eq!(tokens, [None, None, None]);
    assert_eq!(
        logged.matches("the App gave no reading token").count(),
        1,
        "{logged}"
    );
    assert!(logged.contains("account=\"acme\""), "{logged}");

    let mut duty = OwnLogin { refused };
    let tells = duty
        .pass(&mut OwnLoginTold::default(), Timestamp::UNIX_EPOCH)
        .expect("a pass");
    assert_eq!(tells.len(), 2, "{tells:?}");
    let text = &tells[0].text;
    assert!(
        text.contains("`acme`") && text.contains(&key.display().to_string()),
        "{text}"
    );
}
