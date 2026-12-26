//! Who is in a place, and whether only the company reads there.

use co_core::{
    SlackConversation,
    SlackPerson,
};
use co_slack::{
    Room,
    SlackStanding,
};

use crate::made_up::{
    MadeUp,
    Reply,
};

const USERS: &str = "users.list?limit=200";
const MORE: &str = "users.list?limit=200&cursor=next%3D%3D";
const INFO: &str = "conversations.info?channel=C0SHOP";
const MEMBERS: &str = "conversations.members?channel=C0SHOP&limit=200";

const CHANNEL: Reply = Reply(
    200,
    "",
    r#"{"ok":true,"channel":{"id":"C0SHOP","is_channel":true,"is_im":false,"is_shared":false,"is_ext_shared":false}}"#,
);
/// Two pages: Ada is a full member, the application and another program the company let in; Gus is a guest, Eve is of
/// another company, Nil says nothing of himself.
const PAGES: (Reply, Reply) = (
    Reply(
        200,
        "",
        r#"{"ok":true,"members":[
            {"id":"U0ADA","team_id":"T0EXAMPLE","deleted":false,"is_bot":false,"is_restricted":false,"is_ultra_restricted":false},
            {"id":"U0BOT","team_id":"T0EXAMPLE","is_bot":true},
            {"id":"U0GUS","team_id":"T0EXAMPLE","is_bot":false,"is_restricted":true,"is_ultra_restricted":false}
        ],"response_metadata":{"next_cursor":"next=="}}"#,
    ),
    Reply(
        200,
        "",
        r#"{"ok":true,"members":[
            {"id":"U0EVE","team_id":"T0OTHER","is_bot":false,"is_restricted":false,"is_ultra_restricted":false},
            {"id":"U0NIL","team_id":"T0EXAMPLE"},
            {"id":"U0BEN","team_id":"T0EXAMPLE","is_bot":false,"is_restricted":false,"is_ultra_restricted":false}
        ],"response_metadata":{"next_cursor":""}}"#,
    ),
);

/// The channel with `members` in it, as Slack's `info` describes it.
fn room(info: Reply, members: &'static str) -> Room {
    let slack = MadeUp::with(&[
        (INFO, &[info]),
        (USERS, &[PAGES.0]),
        (MORE, &[PAGES.1]),
        (MEMBERS, &[Reply(200, "", members)]),
    ]);
    let shop: SlackConversation = "T0EXAMPLE/C0SHOP".parse().expect("a channel");
    slack.slack().room(&shop).expect("the room")
}

fn person(user: &str) -> SlackPerson {
    format!("T0EXAMPLE/{user}").parse().expect("a person")
}

#[test]
fn a_channel_is_the_company_s_own_while_all_in_it_are_its_members_or_its_programs() {
    for (members, closed) in [
        (r#"{"ok":true,"members":["U0ADA","U0BEN","U0BOT"]}"#, true),
        (r#"{"ok":true,"members":["U0ADA","U0BOT","U0GUS"]}"#, false),
        (r#"{"ok":true,"members":["U0ADA","U0BOT","U0EVE"]}"#, false),
        (r#"{"ok":true,"members":["U0ADA","U0BOT","U0NIL"]}"#, false),
        (
            r#"{"ok":true,"members":["U0ADA","U0BOT","U0NOBODY"]}"#,
            false,
        ),
        (r#"{"ok":true,"members":[]}"#, false),
    ] {
        assert_eq!(room(CHANNEL, members).is_closed(), closed, "{members}");
    }
}

#[test]
fn a_channel_another_company_reads_or_is_asked_into_is_not_the_company_s_own() {
    let members = r#"{"ok":true,"members":["U0ADA","U0BOT"]}"#;
    for info in [
        r#"{"ok":true,"channel":{"id":"C0SHOP","is_shared":true}}"#,
        r#"{"ok":true,"channel":{"id":"C0SHOP","is_ext_shared":true}}"#,
        r#"{"ok":true,"channel":{"id":"C0SHOP","is_org_shared":true}}"#,
        r#"{"ok":true,"channel":{"id":"C0SHOP","is_pending_ext_shared":true}}"#,
        r#"{"ok":true,"channel":{"id":"C0ELSE"}}"#,
    ] {
        assert!(!room(Reply(200, "", info), members).is_closed(), "{info}");
    }
}

#[test]
fn only_a_full_member_stands_as_one() {
    let room = room(CHANNEL, r#"{"ok":true,"members":["U0ADA","U0BOT"]}"#);
    assert_eq!(room.standing(&person("U0ADA")), SlackStanding::Member);
    for user in ["U0BOT", "U0GUS", "U0EVE", "U0NIL", "U0NOBODY"] {
        assert_eq!(
            room.standing(&person(user)),
            SlackStanding::Outside,
            "{user}"
        );
    }
}

#[test]
fn a_direct_message_is_read_by_the_one_it_is_with() {
    let direct = |info| {
        let slack = MadeUp::with(&[
            ("conversations.info?channel=D0ONE", &[Reply(200, "", info)]),
            (USERS, &[PAGES.0]),
            (MORE, &[PAGES.1]),
        ]);
        let one: SlackConversation = "T0EXAMPLE/D0ONE".parse().expect("a conversation");
        slack.slack().room(&one).expect("the room").is_closed()
    };
    assert!(direct(
        r#"{"ok":true,"channel":{"id":"D0ONE","is_im":true,"user":"U0ADA"}}"#
    ));
    assert!(!direct(
        r#"{"ok":true,"channel":{"id":"D0ONE","is_im":true,"user":"U0GUS"}}"#
    ));
    assert!(!direct(
        r#"{"ok":true,"channel":{"id":"D0ONE","is_im":true}}"#
    ));
    assert!(!direct(
        r#"{"ok":true,"channel":{"id":"D0ONE","user":"U0ADA"}}"#
    ));
}
