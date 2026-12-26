//! Which files an approve's list brings its reviewer back for.

use co_store::task::BackFiles;

/// A file whose name holds a pattern's characters stands for itself. Break: read each entry as a pattern alone.
#[test]
fn an_entry_is_the_file_of_that_name_and_a_pattern() {
    let page = "site/pages/[...slug].md.js";
    let written = [page, "src/**", "docs/*.md"].map(str::to_owned);
    let back = BackFiles::of(&written);
    for (file, brings) in [
        (page, true),
        ("src/a/b.rs", true),
        ("docs/plan.md", true),
        ("docs/more/plan.md", false),
        ("site/pages/other.js", false),
    ] {
        assert_eq!(back.hold(file), brings, "{file}");
    }
    assert!(!BackFiles::of(&[]).hold(page));
    assert!(
        BackFiles::of(&["a[b".to_owned()]).hold(page),
        "a list that does not read holds every file"
    );
}
