//! What the application says: the form of a post, and who must not read along.

use std::iter;

use co_core::{
    Approvals,
    Build,
    ChatMessage,
    Config,
    SlackConversation,
    SlackPerson,
};
use co_reader::{
    Leaving,
    OwnSites,
    Proof,
};
use co_slack::{
    Slack,
    SlackCallError,
    Spot,
    Unsaid,
    Utterance,
};
use serde::Deserialize;

use crate::made_up::{
    MadeUp,
    Reply,
};

const INFO: (&str, &[Reply]) = (
    "conversations.info?channel=C0SHOP",
    &[Reply(200, "", r#"{"ok":true,"channel":{"id":"C0SHOP"}}"#)],
);
const USERS: (&str, &[Reply]) = (
    "users.list?limit=200",
    &[Reply(
        200,
        "",
        r#"{"ok":true,"members":[
            {"id":"U0ADA","team_id":"T0EXAMPLE","is_restricted":false,"is_ultra_restricted":false},
            {"id":"U0GUS","team_id":"T0EXAMPLE","is_restricted":true,"is_ultra_restricted":false},
            {"id":"U0BOT","team_id":"T0EXAMPLE","is_bot":true}
        ]}"#,
    )],
);
const MEMBERS: &str = "conversations.members?channel=C0SHOP&limit=200";
const OURS: &[Reply] = &[Reply(200, "", r#"{"ok":true,"members":["U0ADA","U0BOT"]}"#)];
const POSTED: (&str, &[Reply]) = (
    "chat.postMessage",
    &[Reply(
        200,
        "",
        r#"{"ok":true,"channel":"C0SHOP","ts":"1760000005.000100"}"#,
    )],
);

fn shop() -> SlackConversation {
    "T0EXAMPLE/C0SHOP".parse().expect("a channel")
}

fn spot() -> Spot {
    Spot {
        conversation: shop(),
        thread: "1760000000.000100".parse().expect("a time"),
        mark: "1760000003.000100".to_owned(),
    }
}

pub(crate) fn posted(conversation: &str) -> ChatMessage {
    ChatMessage::Slack {
        conversation: conversation.parse().expect("a conversation"),
        time: "1760000005.000100".parse().expect("a time"),
    }
}

fn line() -> Utterance {
    Utterance::Line(Leaving::from("It is so."))
}

/// A post, as Slack gets it.
#[derive(Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct Post {
    channel: String,
    thread_ts: Option<String>,
    text: String,
    blocks: Vec<Block>,
    unfurl_links: bool,
    unfurl_media: bool,
    metadata: Metadata,
}

#[derive(Debug, PartialEq, Eq, Deserialize)]
struct Metadata {
    event_payload: Payload,
}

#[derive(Debug, PartialEq, Eq, Deserialize)]
struct Payload {
    mark: String,
}

#[derive(Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Block {
    RichText { elements: Vec<Rich> },
    Context { elements: Vec<Text> },
}

#[derive(Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Rich {
    RichTextSection {
        elements: Vec<Words>,
    },
    RichTextList {
        style: String,
        indent: u8,
        offset: u8,
        elements: Vec<Rich>,
    },
}

#[derive(Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Words {
    Text { text: String, style: Option<Style> },
}

#[derive(Debug, PartialEq, Eq, Deserialize)]
struct Style {
    bold: bool,
    code: bool,
}

/// `words`, each bold or not, as one section.
fn section(words: &[(&str, bool)]) -> Rich {
    let words = words.iter().map(|&(text, bold)| Words::Text {
        text: text.to_owned(),
        style: bold.then_some(Style { bold, code: false }),
    });
    Rich::RichTextSection {
        elements: words.collect(),
    }
}

#[derive(Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Text {
    PlainText { text: String },
    Mrkdwn { text: String },
}

fn plain(text: &str) -> Text {
    Text::PlainText {
        text: text.to_owned(),
    }
}

/// What stands below a post in a channel.
fn named() -> Text {
    plain(
        "In a channel I read a message that names me, and what was said just before it.",
    )
}

/// The small lines alone that stand below a post.
fn below(notes: Vec<Text>) -> Block {
    Block::Context { elements: notes }
}

/// What Slack gets once `say` ran against an application that is alone with the company.
fn sent(say: impl FnOnce(&Slack)) -> Post {
    let slack = MadeUp::with(&[INFO, USERS, (MEMBERS, OURS), POSTED]);
    say(&slack.slack());
    loop {
        let request = slack.heard();
        if request.line == "POST /api/chat.postMessage" {
            return serde_json::from_str(&request.body).expect("a post");
        }
    }
}

#[test]
fn an_answer_stands_in_its_thread_with_its_places_and_says_who_wrote_it() {
    let approvals: Approvals = Config::load(&Build::compiled())
        .expect("the build files")
        .approvals;
    let proofs = vec![
        Proof::File {
            repo: "ada/shop".parse().expect("a repository"),
            at: "a".repeat(40).parse().expect("a commit"),
            path: "docs/a|b>c.md".to_owned(),
            line: 12,
        },
        Proof::Request(
            "https://github.com/ada/shop/pull/7"
                .parse()
                .expect("a request"),
        ),
        Proof::Page("Known problems".to_owned()),
    ];
    let text = "A \"half\" \\ of <!channel> & more\nis shut.";
    let answer = Leaving::of(text, proofs, [], &OwnSites::default(), &approvals)
        .expect("it leaves");
    let post = sent(|slack| {
        let said = slack
            .say(&spot(), &Utterance::Answer(answer))
            .expect("said");
        assert_eq!(said, posted("T0EXAMPLE/C0SHOP"));
    });
    let said = section(&[(text, false)]);
    let text = "A \"half\" \\ of &lt;!channel&gt; &amp; more\nis shut.";
    let file = format!(
        "<https://github.com/ada/shop/blob/{}/docs/a%7Cb%3Ec.md#L12|docs/a|b&gt;c.md:12>",
        "a".repeat(40)
    );
    let links = vec![
        Text::Mrkdwn { text: file },
        Text::Mrkdwn {
            text: "<https://github.com/ada/shop/pull/7|ada/shop#7>".to_owned(),
        },
    ];
    let notice = plain("Written by an AI. Please check it before you rely on it.");
    let expected = Post {
        channel: "C0SHOP".to_owned(),
        thread_ts: Some("1760000000.000100".to_owned()),
        text: text.to_owned(),
        blocks: vec![
            Block::RichText {
                elements: vec![said],
            },
            below(links),
            below(vec![notice, named()]),
        ],
        unfurl_links: false,
        unfurl_media: false,
        metadata: Metadata {
            event_payload: Payload {
                mark: "1760000003.000100".to_owned(),
            },
        },
    };
    assert_eq!(post, expected);
}

#[test]
fn lists_and_bold_words_go_out_in_slack_s_own_form() {
    let approvals = Config::load(&Build::compiled())
        .expect("the build files")
        .approvals;
    let text =
        "Two fees:\n- **The network's:** small\n- ours\n\nIn steps:\n\n2. Pay\n3. Wait";
    let answer = Leaving::of(text, Vec::new(), [], &OwnSites::default(), &approvals)
        .expect("it leaves");
    let post =
        sent(|slack| drop(slack.say(&spot(), &Utterance::Line(answer)).expect("said")));
    let list = |style: &str, offset, elements| Rich::RichTextList {
        style: style.to_owned(),
        indent: 0,
        offset,
        elements,
    };
    let elements = vec![
        section(&[("Two fees:", false)]),
        list(
            "bullet",
            0,
            vec![
                section(&[("The network's:", true), (" small", false)]),
                section(&[("ours", false)]),
            ],
        ),
        section(&[("\n", false), ("In steps:", false)]),
        list(
            "ordered",
            1,
            vec![section(&[("Pay", false)]), section(&[("Wait", false)])],
        ),
    ];
    assert_eq!(
        post.blocks,
        [Block::RichText { elements }, below(vec![named()])]
    );
    assert_eq!(
        post.text,
        "Two fees:\n- The network's: small\n- ours\n\nIn steps:\n2. Pay\n3. Wait"
    );
}

/// Break: hand Slack each depth as it is; or take a paragraph of a deep point for one of the point below it.
#[test]
fn a_list_far_down_stands_no_deeper_than_slack_is_asked_for() {
    let text =
        "- 0\n  - 1\n    - 2\n      - 3\n        - 4\n          - 5\n\n          still 4";
    let line = Utterance::Line(Leaving::from(text));
    let post = sent(|slack| drop(slack.say(&spot(), &line).expect("said")));
    let mut elements: Vec<Rich> = [0, 1, 2, 3, 4, 4]
        .into_iter()
        .zip(["0", "1", "2", "3", "4", "5"])
        .map(|(indent, point)| Rich::RichTextList {
            style: "bullet".to_owned(),
            indent,
            offset: 0,
            elements: vec![section(&[(point, false)])],
        })
        .collect();
    elements.push(section(&[("\n", false), ("still 4", false)]));
    assert_eq!(
        post.blocks,
        [Block::RichText { elements }, below(vec![named()])]
    );
}

/// Break: give a post up once Slack refuses its form.
#[test]
fn a_post_whose_form_is_refused_goes_out_in_plain_words() {
    for refused in [
        r#"{"ok":false,"error":"invalid_blocks"}"#,
        r#"{"ok":false,"error":"invalid_blocks_format"}"#,
        r#"{"ok":false,"error":"msg_blocks_too_long"}"#,
    ] {
        let (method, taken) = POSTED;
        let answers = [Reply(200, "", refused), taken[0]];
        let slack = MadeUp::with(&[INFO, USERS, (MEMBERS, OURS), (method, &answers)]);
        let said = Utterance::Answer(Leaving::from("Two:\n- **one**\n- two"));
        let post = slack.slack().say(&spot(), &said).expect("said");
        assert_eq!(post, posted("T0EXAMPLE/C0SHOP"));
        let mut posts = iter::repeat_with(|| slack.heard())
            .filter(|request| request.line.ends_with(method))
            .map(|request| -> Post {
                serde_json::from_str(&request.body).expect("a post")
            });
        let mut next = || posts.next().expect("a post");
        let (mut first, mut second) = (next(), next());
        let words = Block::RichText {
            elements: vec![section(&[("Two:\n- one\n- two", false)])],
        };
        assert_ne!(first.blocks[0], words);
        assert_eq!(second.blocks[0], words);
        // All else is the same post.
        second.blocks[0] = Block::RichText { elements: vec![] };
        first.blocks[0] = Block::RichText { elements: vec![] };
        assert_eq!(first, second);
    }
}

/// Breaks: ask who is in the room once, when the question comes; or post whatever the room.
#[test]
fn a_text_stays_where_a_guest_came_in_and_the_guest_reads_one_line_alone() {
    let guest = &[
        OURS[0],
        Reply(
            200,
            "",
            r#"{"ok":true,"members":["U0ADA","U0BOT","U0GUS"]}"#,
        ),
    ];
    let slack = MadeUp::with(&[INFO, USERS, (MEMBERS, guest), POSTED]);
    let calls = slack.slack();
    calls.say(&spot(), &line()).expect("said");
    let refused = calls.say(&spot(), &line()).expect_err("overheard");
    assert!(matches!(refused, Unsaid::Overheard), "{refused}");
    calls.turn_away(&spot()).expect("said");

    let posts: Vec<Post> = (0..8)
        .map(|_| slack.heard())
        .filter(|request| request.line.ends_with("chat.postMessage"))
        .map(|request| serde_json::from_str(&request.body).expect("a post"))
        .collect();
    let texts: Vec<&str> = posts.iter().map(|post| post.text.as_str()).collect();
    assert_eq!(
        texts,
        ["It is so.", "I answer only in the company's own channels."]
    );
    // Whoever is turned away is not asked to name it again.
    assert_eq!(posts[0].blocks[1..], [below(vec![named()])]);
    assert_eq!(posts[1].blocks.len(), 1);
}

/// Break: say it where the application reads each message.
#[test]
fn a_direct_message_and_news_to_one_person_ask_for_no_name() {
    let direct = r#"{"ok":true,"channel":{"id":"D0ADA","is_im":true,"user":"U0ADA"}}"#;
    let slack = MadeUp::with(&[
        (
            "conversations.info?channel=D0ADA",
            &[Reply(200, "", direct)],
        ),
        USERS,
        POSTED,
    ]);
    let spot = Spot {
        conversation: "T0EXAMPLE/D0ADA".parse().expect("a direct message"),
        ..spot()
    };
    slack.slack().say(&spot, &line()).expect("said");
    let person: SlackPerson = "T0EXAMPLE/U0ADA".parse().expect("a person");
    slack.slack().tell(&person, "news", &line()).expect("told");
    let mut posts = iter::repeat_with(|| slack.heard())
        .filter(|request| request.line.ends_with("chat.postMessage"))
        .map(|request| -> Post { serde_json::from_str(&request.body).expect("a post") });
    for way in ["said", "told"] {
        let post = posts.next().expect("a post");
        assert_eq!(post.blocks.len(), 1, "{way}: {post:?}");
    }
}

#[test]
fn somebody_is_told_alone_only_while_they_are_a_member() {
    let slack = MadeUp::with(&[
        USERS,
        (
            "chat.postMessage",
            &[Reply(
                200,
                "",
                r#"{"ok":true,"channel":"D0ONE","ts":"1760000005.000100"}"#,
            )],
        ),
    ]);
    let tell = |user: &str| {
        let person: SlackPerson = format!("T0EXAMPLE/{user}").parse().expect("a person");
        slack.slack().tell(&person, "news", &line())
    };
    assert_eq!(tell("U0ADA").expect("said"), posted("T0EXAMPLE/D0ONE"));
    for user in ["U0GUS", "U0BOT", "U0NOBODY"] {
        assert!(matches!(tell(user), Err(Unsaid::Overheard)), "{user}");
    }
}

#[test]
fn a_post_is_taken_back_once_and_one_that_is_gone_is_no_fault() {
    let slack = MadeUp::with(&[(
        "chat.delete",
        &[
            Reply(
                200,
                "",
                r#"{"ok":true,"channel":"C0SHOP","ts":"1760000005.000100"}"#,
            ),
            Reply(200, "", r#"{"ok":false,"error":"message_not_found"}"#),
            Reply(200, "", r#"{"ok":false,"error":"cant_delete_message"}"#),
        ],
    )]);
    let unsay = || {
        slack
            .slack()
            .unsay(&shop(), "1760000005.000100".parse().expect("a time"))
    };
    unsay().expect("gone");
    assert_eq!(
        slack.heard().body,
        r#"{"channel":"C0SHOP","ts":"1760000005.000100"}"#
    );
    unsay().expect("gone");
    let refused = unsay().expect_err("refused");
    assert!(
        matches!(refused, SlackCallError::Refused { .. }),
        "{refused}"
    );
}
