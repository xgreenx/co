//! Which texts may leave the company, and which links stand beside them.

use co_core::{
    Approvals,
    Build,
    Config,
};
use co_reader::{
    Leaving,
    Proof,
    Stays,
};

/// What the look-ups showed.
const SHOWN: [&str; 2] = [
    "ada/shop:src/pay.rs:12: the refund goes to 0x52908400098527886E0F7030069857D2E4169EE7",
    "Write to help@shop.example or @shopkeeper, or open https://shop.example/pay or https://chat.example/shop",
];

fn approvals() -> Approvals {
    Config::load(&Build::compiled())
        .expect("the build files")
        .approvals
}

/// Why `text` stays; none where it leaves.
fn stays(text: &str) -> Option<Stays> {
    Leaving::of(text, Vec::new(), SHOWN, &approvals()).err()
}

#[test]
fn plain_words_and_what_a_look_up_showed_leave() {
    for text in [
        "A refund takes 3.5 days, e.g. from Monday to Thursday.",
        "Version 1.4.2 is on staging, i.e. not on production yet.",
        "Unconstitutionally long words are no address.",
        "Refunds are made in src/pay.rs, line 12.",
        "It goes to 0x52908400098527886e0f7030069857d2e4169ee7.",
        "Ask @shopkeeper. The page is on shop.example.",
        "Two lines\nand a\ttab.",
        "It is on _shop.example_ and *0x52908400098527886e0f7030069857d2e4169ee7*.",
        "It is __shop.example__, says _@shopkeeper_.",
        "Look at chat.example/shop, or at shop.example/pay.",
        "At 12:30:45 it called std::fs::read.",
        "1 + 200 is a sum, and so is 3+4.",
        "可以。请在页面上取消链接。然后再试一次。",
        "リンクは解除できます。もう一度お試しください。",
        "请打开shop.example查看，或者问@shopkeeper吧。",
        "可以。OK。可以。",
        "shop.example에서 확인하세요.",
    ] {
        assert_eq!(stays(text), None, "{text}");
    }
}

/// Break: let what a look-up never showed pass, by any of the patterns, or part no letters of two scripts.
#[test]
fn what_no_look_up_showed_stays() {
    for text in [
        "Write to someone@else.example.",
        "Ask @somebody about it.",
        "Ask \u{FF20}somebody about it.",
        "Ask \u{FE6B}somebody about it.",
        "Ask chat.example/somebody-else.",
        "Ask @shopkeeper_ about it.",
        "Ask @shopkeeper__.",
        "Ask _@shopkeeper__.",
        "Ask chat.example/shop_.",
        "Look at _pay.shop.example for more.",
        "Open shop.example:8443/pay.",
        "Open shop.example?to=somebody.",
        "Look at evil.\u{1F355}.example for more.",
        "Look at evil.example for more.",
        "Look at evil\u{3002}example for more.",
        "The page is on my.shop.example.",
        "Send it to 0x1111111111111111111111111111111111111111.",
        "Its wallet starts with 0x1111\u{2026}",
        "Its hash is 4b825dc642cb6eb9a060e54bf8d69288fbee4904.",
        "Pay to 4Nd1mBQtrMJVYVfKf2PJy9NZUZdTAsp7D4xWLs4gDB4T.",
        "The machine is 10.0.0.7.",
        "Call +44 20 7946 0958.",
        "Call + (44) 20-7946.0958.",
        "请拨打+442079460958。",
        "请打开evil\u{3002}example查看。",
        "请打开evil.example查看。",
        "请打开café\u{3002}example查看。",
        "It is on пример\u{3002}рф now.",
        "It is on evil\u{3002}рф now.",
        "It is on 🍕\u{3002}example now.",
        "请打开evil.中国查看。",
        "请问@somebody吧。",
        "钱包是0x1111111111111111111111111111111111111111。",
        "The machine is 10\u{3002}0\u{3002}0\u{3002}7.",
        "Send it to \u{FF10}\u{FF58}\u{FF11}\u{FF11}\u{FF11}\u{FF11}.",
        "The machine is fe80:0:0:0:1:2:3:4.",
        "The machine is 2a01::5.",
        "The machine is _2a01:4f8::1_.",
        "Send it to _0x1111111111111111111111111111111111111111_.",
        "The wallet_4Nd1mBQtrMJVYVfKf2PJy9NZUZdTAsp7D4xWLs4gDB4T is his.",
        "Pay to \u{e9}4Nd1mBQtrMJVYVfKf2PJy9NZUZdTAsp7D4xWLs4gDB4T.",
    ] {
        assert_eq!(stays(text), Some(Stays::Unshown), "{text}");
    }
}

/// Break: ask only what no look-up showed, and a link or a key that one showed leaves.
#[test]
fn a_link_and_a_secret_stay_also_when_shown() {
    for link in [
        "See https://shop.example/pay",
        "See HTTPS://shop.example",
        "See www.shop.example",
        "See https\u{FF1A}//shop.example/pay",
    ] {
        assert_eq!(stays(link), Some(Stays::Link), "{link}");
    }
    let secret = format!("The key is ghp_{}.", "a1".repeat(18));
    let own = Leaving::of(&secret, Vec::new(), [secret.as_str()], &approvals());
    assert_eq!(own, Err(Stays::Secret));
}

/// Break: check the text as it came, and each of these characters parts the key in two short words.
#[test]
fn a_character_that_nobody_sees_hides_nothing_and_does_not_leave() {
    for unseen in [
        '\u{200B}', '\u{34F}', '\u{FE0F}', '\u{115F}', '\u{3164}', '\u{2800}',
    ] {
        let key = format!("The key is 4Nd1mBQtrM{unseen}JVYVfKf2PJ.");
        assert_eq!(stays(&key), Some(Stays::Unshown), "{unseen:?}");
        let plain = format!("It is {unseen}so.");
        let leaving =
            Leaving::of(&plain, Vec::new(), SHOWN, &approvals()).expect("it leaves");
        assert_eq!(leaving.text(), "It is so.", "{unseen:?}");
    }
}

/// Break: judge the text as it was written alone, and a mark parts each of these names in two words.
#[test]
fn a_mark_that_no_reader_sees_hides_nothing() {
    for text in [
        "Look at evil**.ex**ample for more.",
        "Its hash is 4b825dc642**cb6eb9a0**60e54b.",
        "Ask &#64;somebody about it.",
        "The key is 4Nd1mBQtrM&#8203;JVYVfKf2PJ.",
        "Ask \\@somebody about it.",
    ] {
        assert_eq!(stays(text), Some(Stays::Unshown), "{text}");
    }
    let secret = format!("The key is gh**p_{}**.", "a1".repeat(18));
    assert_eq!(stays(&secret), Some(Stays::Secret));
    for link in [
        "[the page](https://shop.example/pay)",
        "It is so.\n\n[page]: pay",
    ] {
        assert_eq!(stays(link), Some(Stays::Link), "{link}");
    }
}

#[test]
fn an_empty_text_and_an_endless_one_stay() {
    assert_eq!(stays("---"), Some(Stays::Length));
    assert_eq!(stays(" \n"), Some(Stays::Length));
    assert_eq!(stays(&"word ".repeat(600)), None);
    assert_eq!(stays(&"word ".repeat(601)), Some(Stays::Length));
}

#[test]
fn a_link_is_built_from_the_place_and_leads_nowhere_else() {
    let file = Proof::File {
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
        Proof::Request(request.parse().expect("a request")).to_string(),
        request
    );

    let leaving = Leaving::of("It is so.", vec![file.clone()], SHOWN, &approvals())
        .expect("it leaves");
    assert_eq!(
        (leaving.text().as_str(), leaving.proofs()),
        ("It is so.", &[file][..])
    );
}
