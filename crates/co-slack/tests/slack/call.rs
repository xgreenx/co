//! Slack's calls: which token each carries, and what each refusal becomes.

use std::{
    fs,
    path::Path,
    time::Duration,
};

use co_slack::{
    APP_TOKEN,
    BOT_TOKEN,
    Slack,
    SlackCallError,
    SlackHost,
};

use crate::made_up::{
    MadeUp,
    Reply,
    Request,
    own,
};

const OWN: &str = r#"{"ok":true,"team":"Shop","user":"bot","team_id":"T0EXAMPLE","user_id":"U0BOT","bot_id":"B0BOT"}"#;

#[test]
fn the_application_learns_who_it_is_with_the_token_that_reads() {
    let slack = MadeUp::with(&[("auth.test", &[Reply(200, "", OWN)])]);
    assert_eq!(slack.slack().own().expect("an answer"), own());
    let request = Request {
        line: "POST /api/auth.test".to_owned(),
        bearer: "Bearer xoxb-made-up".to_owned(),
        body: String::new(),
    };
    assert_eq!(slack.heard(), request);
}

#[test]
fn a_refusal_says_whether_and_when_to_ask_again() {
    let why = |reply| {
        MadeUp::with(&[("auth.test", &[reply])])
            .slack()
            .own()
            .expect_err("refused")
    };
    let busy = why(Reply(429, "Retry-After: 30\r\n", ""));
    assert!(
        matches!(busy, SlackCallError::Busy { after, .. } if after == Duration::from_secs(30)),
        "{busy}"
    );
    let busy = why(Reply(429, "", ""));
    assert!(
        matches!(busy, SlackCallError::Busy { after, .. } if after == Duration::from_secs(60)),
        "{busy}"
    );
    let refused = why(Reply(200, "", r#"{"ok":false,"error":"token_revoked"}"#));
    assert!(
        matches!(&refused, SlackCallError::Refused { error, .. } if error == "token_revoked"),
        "{refused}"
    );
    let down = why(Reply(503, "", "<html>down</html>"));
    assert!(matches!(down, SlackCallError::Unreached { .. }), "{down}");
    let strange = why(Reply(200, "", "<html>sign in</html>"));
    assert!(
        matches!(strange, SlackCallError::Answer { .. }),
        "{strange}"
    );
}

#[test]
fn a_file_without_a_token_of_its_kind_is_refused_and_not_shown() {
    let folder = tempfile::tempdir().expect("a folder");
    fs::write(folder.path().join(APP_TOKEN), "xapp-made-up").expect("a token");
    let open =
        || Slack::open(SlackHost::Slack, folder.path(), Path::new("/usr/bin/curl"));
    assert!(matches!(
        open(),
        Err(SlackCallError::Token {
            name: BOT_TOKEN,
            ..
        })
    ));
    for text in [
        "",
        "xapp-the-other",
        "xoxb-made-up\nurl = \"http://else.example\"",
    ] {
        fs::write(folder.path().join(BOT_TOKEN), text).expect("a text");
        let error = open().expect_err("refused");
        assert_eq!(
            error.to_string(),
            "bot-token: no token that starts with xoxb-",
            "{text:?}"
        );
    }
    fs::write(folder.path().join(BOT_TOKEN), "xoxb-made-up").expect("a token");
    assert!(!format!("{:?}", open().expect("the tokens")).contains("made-up"));
}
