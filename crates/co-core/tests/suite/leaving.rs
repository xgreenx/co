//! Which texts may leave the company, and which links stand beside them.

use co_core::{Approvals, Build, Config, Leaving, Source, Stays};

/// What the look-ups showed.
const SHOWN: [&str; 2] = [
    "ada/shop:src/pay.rs:12: the refund goes to 0x52908400098527886E0F7030069857D2E4169EE7",
    "Write to help@shop.example or @shopkeeper, or open https://shop.example/pay",
];

fn approvals() -> Approvals {
    Config::load(&Build::compiled()).expect("the build files").approvals
}

/// Why `text` stays; none where it leaves.
fn stays(text: &str) -> Option<Stays> {
    Leaving::of(text, Vec::new(), SHOWN, &approvals()).err()
}

#[test]
fn plain_words_and_what_a_look_up_showed_leave() {
    for text in [
        "A refund takes 3.5 days, e.g. from Monday to Thursday.",
        "Version 1.4.2 is on testnet, i.e. not on mainnet yet.",
        "Unconstitutionally long words are no address.",
        "Refunds are made in src/pay.rs, line 12.",
        "It goes to 0x52908400098527886e0f7030069857d2e4169ee7.",
        "Ask @shopkeeper. The page is on shop.example.",
        "Two lines\nand a\ttab.",
    ] {
        assert_eq!(stays(text), None, "{text}");
    }
}

/// Break: let what a look-up never showed pass, by any of the patterns.
#[test]
fn what_no_look_up_showed_stays() {
    for text in [
        "Write to someone@else.example.",
        "Ask @somebody about it.",
        "Ask \u{FF20}somebody about it.",
        "Look at evil.example for more.",
        "Look at evil\u{3002}example for more.",
        "The page is on my.shop.example.",
        "Send it to 0x1111111111111111111111111111111111111111.",
        "Its wallet starts with 0x1111\u{2026}",
        "Its hash is 4b825dc642cb6eb9a060e54bf8d69288fbee4904.",
        "Pay to 4Nd1mBQtrMJVYVfKf2PJy9NZUZdTAsp7D4xWLs4gDB4T.",
        "The machine is 10.0.0.7.",
        "The machine is fe80:0:0:0:1:2:3:4.",
    ] {
        assert_eq!(stays(text), Some(Stays::Unshown), "{text}");
    }
}

/// Breaks: let a link pass that a look-up showed; let a character that nobody sees part a word.
#[test]
fn a_link_a_secret_and_an_unseen_character_stay_also_when_shown() {
    for link in [
        "See https://shop.example/pay",
        "See HTTPS://shop.example",
        "See www.shop.example",
    ] {
        assert_eq!(stays(link), Some(Stays::Link), "{link}");
    }
    let secret = format!("The key is ghp_{}.", "a1".repeat(18));
    let own = Leaving::of(&secret, Vec::new(), [secret.as_str()], &approvals());
    assert_eq!(own, Err(Stays::Secret));
    assert_eq!(stays("Ask @\u{200B}somebody"), Some(Stays::Unseen));
}

#[test]
fn an_empty_text_and_an_endless_one_stay() {
    assert_eq!(stays(" \n"), Some(Stays::Length));
    assert_eq!(stays(&"word ".repeat(600)), None);
    assert_eq!(stays(&"word ".repeat(601)), Some(Stays::Length));
}

#[test]
fn a_link_is_built_from_the_place_and_leads_nowhere_else() {
    let file = Source::File {
        repo: "ada/shop".parse().expect("a repository"),
        at: "a".repeat(40).parse().expect("a commit"),
        path: "docs/a b#c?.md".to_owned(),
        line: 7,
    };
    let link = format!(
        "https://github.com/ada/shop/blob/{}/docs/a%20b%23c%3F.md#L7",
        "a".repeat(40)
    );
    assert_eq!(file.to_string(), link);
    let request = "https://github.com/ada/shop/pull/7";
    assert_eq!(
        Source::Request(request.parse().expect("a request")).to_string(),
        request
    );

    let leaving = Leaving::of("It is so.", vec![file.clone()], SHOWN, &approvals()).expect("it leaves");
    assert_eq!((leaving.text(), leaving.sources()), ("It is so.", &[file][..]));
}
