//! Which texts may leave the company, and which links stand beside them.

use std::collections::BTreeSet;

use co_core::{
    Approvals,
    Build,
    Config,
};
use co_reader::{
    Leaving,
    NoSite,
    OwnSites,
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
    Leaving::of(text, Vec::new(), SHOWN, &OwnSites::default(), &approvals()).err()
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
    let own = Leaving::of(
        &secret,
        Vec::new(),
        [secret.as_str()],
        &OwnSites::default(),
        &approvals(),
    );
    assert_eq!(own, Err(Stays::Secret));
}

/// The one of `address` as our own site.
fn site(address: &str) -> Result<OwnSites, NoSite> {
    OwnSites::try_from(BTreeSet::from([address.to_owned()]))
}

/// Our own site.
fn sites() -> OwnSites {
    site("https://shop.test").expect("a site")
}

/// Break: ask of our own address what is asked of others.
#[test]
fn an_address_of_our_own_site_leaves() {
    for text in [
        "https://shop.test",
        "Open https://shop.test.",
        "shop.test",
        "Open shop.test, please.",
        "The shop (shop.test) and shop.test's fees, or shop.test\u{2019}s.",
        "Is it on https://shop.test?!",
        "请打开 https://shop.test。",
        "请打开 (https://shop.test）， 或 shop.test！",
        "The shop (https://shop.test) takes cards (more on https://shop.test).",
        "Twice:\n\n- https://shop.test\n- https://shop.test, and\n- https://shop.test https://shop.test",
    ] {
        let leaving = Leaving::of(text, Vec::new(), [], &sites(), &approvals());
        assert!(leaving.is_ok(), "{text}: {leaving:?}");
    }
    let text = "Open https://shop.test.";
    let leaving = Leaving::of(text, Vec::new(), [], &sites(), &approvals());
    assert_eq!(leaving.expect("it leaves").text(), text);
}

/// Break: take the name before a host for a part of the site after it.
#[test]
fn a_site_under_another_leaves_once_it_is_listed() {
    let both = ["https://shop.test", "https://beta.shop.test"].map(String::from);
    let both = OwnSites::try_from(BTreeSet::from(both)).expect("two sites");
    for text in [
        "Try it on https://beta.shop.test first.",
        "Try it on beta.shop.test first, then on shop.test.",
    ] {
        let leaving = Leaving::of(text, Vec::new(), [], &both, &approvals());
        assert!(leaving.is_ok(), "{text}: {leaving:?}");
    }
    let other = "Try it on gamma.shop.test first.";
    let leaving = Leaving::of(other, Vec::new(), [], &both, &approvals());
    assert_eq!(leaving, Err(Stays::Unshown));
}

/// Break: list what is more than a site, and whatever stands behind its host leaves with it.
#[test]
fn a_site_is_a_host_and_nothing_behind_it() {
    for more in [
        "https://shop.test/",
        "https://shop.test/x",
        "https://shop.test:444",
        "https://ada@shop.test",
        "https://*.shop.test",
        "https://Shop.test",
        "https://shop.test ",
        "https://127.0.0.1",
        "https://shop",
        "http://shop.test",
        "shop.test",
    ] {
        let refused = site(more).expect_err(more).to_string();
        assert!(refused.contains("is no address of a site"), "{refused}");
    }
}

/// Break: go by the beginning of an address or by its host; let a link leave since a look-up showed it; find it in the folded
/// text; join the words around it; leave nothing behind an `@`; or let Markdown give it other words.
#[test]
fn an_address_that_only_looks_like_ours_stays() {
    let shown = ["See https://shop.test/x/somebody and shop.test/x/somebody"];
    for text in [
        "See https://shop.test/x/somebody.",
        "See https://shop.test/",
        "See https://shop.test//x.",
        "See https://shop.test?to=somebody",
        "See https://shop.test#x",
        "See https://shop.test/faq",
        "See https://shop.test:444",
        "See https://shop.test@evil.example",
        "See https://shop.test.evil.example",
        "See https://shop.test,evil.example",
        "See https://shop.test。evil.example",
        "See https://shop.test，evil.example",
        "See https://shop.test)evil.example",
        "See https://shop.test|words",
        "See https://shop.test\\@evil.example",
        "See https://shop.test%2Fx",
        "See https://shop.test\u{A0}x",
        "See https://shop.test**.evil.example**",
        "See https://shop.test&#46;evil.example",
        "See https://beta.shop.test",
        "See http://shop.test",
        "See HTTPS://shop.test",
        "See https://Shop.test",
        "See www.shop.test",
        "See \u{FF48}ttps://shop.test",
        "See https://shop\u{FF0E}test",
        "See javascript:https://shop.test",
        "See https://shop.test and https://evil.example.",
        "[your wallet](https://shop.test)",
        "[your wallet]( https://shop.test )",
        "![a picture](https://shop.test)",
        "<https://shop.test>",
        "view-source:https://shop.test",
    ] {
        let leaving = Leaving::of(text, Vec::new(), shown, &sites(), &approvals());
        assert_eq!(leaving, Err(Stays::Link), "{text}");
    }
    for text in [
        "It is somebody.x.shop.test",
        "It is beta.shop.test",
        "It is \u{20AC}.shop.test",
        "It is me@shop.test",
        "Write to ada@ shop.test.",
        "Write to ada @ shop.test.",
        "Write to ada @  (shop.test).",
        "Write to ada \u{FF20} shop.test.",
        "Write to ada@ https://shop.test",
        "It is shop.test'site",
        "It is Shop.test",
    ] {
        let leaving = Leaving::of(text, Vec::new(), [], &sites(), &approvals());
        assert_eq!(leaving, Err(Stays::Unshown), "{text}");
    }
    let parted = "The key is 4Nd1mBQtrM https://shop.test JVYVfKf2PJ.";
    assert!(Leaving::of(parted, Vec::new(), [], &sites(), &approvals()).is_ok());
}

/// Break: ask first whether a look-up showed the page, or go by one way to write what stands behind the host.
#[test]
fn a_page_of_our_own_site_stays_also_when_shown() {
    for text in [
        "It is shop.test/x/somebody.",
        "It is shop.test/",
        "It is shop.test /x/somebody.",
        "It is https://shop.test /x/somebody.",
        "It is shop.test ?send",
        "It is shop.test  #x",
        "It is shop.test./x/somebody",
        "It is shop.test?send",
        "It is shop.test#x",
        "It is shop.test:444",
        "It is shop.test\\x",
        "It is Shop.test/x/somebody",
        "It is _shop.test/x/somebody_",
        "It is shop.test*/x/somebody*",
        "It is shop.test\u{FF0F}x\u{FF0F}somebody",
        "It is shop.test\u{2044}x\u{2044}somebody",
        "It is shop.test\u{2215}x\u{2215}somebody",
        "请打开shop.test/x/somebody",
        "See see/shop.test/x/somebody.",
        "See x-owner/shop.test/x/somebody.",
        "Both shop.test and shop.test/x/somebody",
    ] {
        for shown in [None, Some(text)] {
            let sites = sites().beside(["Owner/shop.test"]);
            let leaving = Leaving::of(text, Vec::new(), shown, &sites, &approvals());
            assert_eq!(leaving, Err(Stays::Page), "{text}, shown: {shown:?}");
        }
    }
}

/// Break: take the end of another host or the name of a repository of the sources for our own site, a number for a part of a page, or the mark
/// that ends a sentence for a query.
#[test]
fn a_shown_page_of_a_site_that_is_not_listed_leaves() {
    for text in [
        "It is beta.shop.test/x/somebody.",
        "It is myshop.test/x/somebody.",
        "It is shop.test.example/x/somebody.",
        "It is in owner/shop.test/src/app.rs.",
        "It is in _Owner/shop.test/src/app.rs_.",
        "See owner/shop.test#12.",
        "In shop.test #12 it is mended.",
        "Is it on **shop.test?**",
        "Is it on shop.test / beta.shop.test?",
    ] {
        let sites = sites().beside(["Owner/shop.test"]);
        let leaving = Leaving::of(text, Vec::new(), [text], &sites, &approvals());
        assert!(leaving.is_ok(), "{text}: {leaving:?}");
    }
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
        let leaving = Leaving::of(
            &plain,
            Vec::new(),
            SHOWN,
            &OwnSites::default(),
            &approvals(),
        )
        .expect("it leaves");
        assert_eq!(leaving.text(), "It is so.", "{unseen:?}");
    }
}

/// Break: judge the text as it was written alone, and a mark parts each of these names in two words.
#[test]
fn a_mark_that_no_reader_sees_hides_nothing() {
    for text in [
        "Look at evil.**example** for more.",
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

    let leaving = Leaving::of(
        "It is so.",
        vec![file.clone()],
        SHOWN,
        &OwnSites::default(),
        &approvals(),
    )
    .expect("it leaves");
    assert_eq!(
        (leaving.text().as_str(), leaving.proofs()),
        ("It is so.", &[file][..])
    );
}
