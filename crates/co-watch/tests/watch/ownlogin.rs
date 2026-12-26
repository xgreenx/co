//! What the leads hear when the App gives the daemon no reading token.

use std::time::Duration;

use co_core::{MANAGER, TEAM_LEAD};
use co_messages::messages::record::Wake;
use co_watch::duty::Duty as _;
use co_watch::ownlogin::{OwnLogin, OwnLoginTold, Refused};
use jiff::Timestamp;

/// Breaks: tell at each refusal; keep what was told by the reason, which changes; or never tell again.
#[test]
fn an_account_without_a_token_is_told_to_the_leads_once_a_day() {
    let refused = Refused::default();
    let mut duty = OwnLogin {
        refused: refused.clone(),
    };
    let mut told = OwnLoginTold::default();
    let mut pass = |hours: u64| {
        let now = Timestamp::UNIX_EPOCH + Duration::from_secs(hours * 3600);
        let tells = duty.pass(&mut told, now).expect("a pass");
        assert!(
            tells.iter().all(|tell| tell.notice && tell.wake == Wake::Now),
            "{tells:?}"
        );
        let tells = tells.into_iter().map(|tell| (tell.address, tell.text));
        tells.collect::<Vec<_>>()
    };
    assert_eq!(pass(0), []);

    refused.note("acme", &"too many open files");
    refused.note("acme", &"the key is not read");
    let first = pass(1);
    let to: Vec<&str> = first.iter().map(|(address, _)| address.as_str()).collect();
    assert_eq!(to, [MANAGER, TEAM_LEAD]);
    assert!(
        first[0].1.contains("`acme`") && first[0].1.contains("the key is not read"),
        "{first:?}"
    );

    refused.note("acme", &"GitHub answered 502");
    refused.note("orbit", &"GitHub answered 502");
    let second = pass(2);
    assert!(second.len() == 2 && second[0].1.contains("`orbit`"), "{second:?}");
    assert_eq!(pass(26), [], "nothing was refused since");
    refused.note("acme", &"GitHub answered 502");
    assert_eq!(pass(27).len(), 2);
}

/// Break: forget a refusal before its message is out.
#[test]
fn a_refusal_is_told_at_the_next_look_where_its_message_did_not_go_out() {
    let refused = Refused::default();
    let mut duty = OwnLogin {
        refused: refused.clone(),
    };
    refused.note("acme", &"the key is not read");
    let told = OwnLoginTold::default();
    let mut pass = |told: &mut OwnLoginTold| duty.pass(told, Timestamp::UNIX_EPOCH).expect("a pass").len();
    assert_eq!(
        pass(&mut told.clone()),
        2,
        "what it told is dropped, as where a message fails"
    );
    let mut kept = told;
    assert_eq!(pass(&mut kept), 2);
    assert_eq!(pass(&mut kept), 0);
}
