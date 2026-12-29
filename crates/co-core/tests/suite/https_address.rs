//! The addresses that a page names.

use co_core::HttpsAddress;

/// Breaks, each in turn: take a file of another host for one of the page's; or read a path from the wrong folder.
#[test]
fn a_page_names_files_of_its_own_host() {
    let page = |text: &str| text.parse::<HttpsAddress>().expect("an address");
    for (at, named, meant) in [
        ("https://a.example", "/x.js", Some("https://a.example/x.js")),
        ("https://a.example", "x.js", Some("https://a.example/x.js")),
        (
            "https://a.example/shop/till",
            "x.js",
            Some("https://a.example/shop/x.js"),
        ),
        (
            "https://a.example/shop/till",
            "/x.js",
            Some("https://a.example/x.js"),
        ),
        (
            "https://a.example",
            "https://a.example/x.js",
            Some("https://a.example/x.js"),
        ),
        ("https://a.example", "https://a.example.org/x.js", None),
        ("https://a.example", "http://a.example/x.js", None),
        ("https://a.example", "//b.example/x.js", None),
        ("https://a.example", "/x.js?v=1", None),
    ] {
        let found = page(at).beside(named);
        assert_eq!(found, meant.map(page), "{named} at {at}");
    }
}
