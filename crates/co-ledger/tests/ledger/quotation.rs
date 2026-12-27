//! `notes::Quotation`: words found in a text whatever their case and spacing.

use co_ledger::notes::Quotation;

/// Its pieces stand in their order, `…` for words left out. Break: look for each piece from the text's start.
#[test]
fn a_quotation_stands_where_its_pieces_follow_each_other() {
    let text = "! [remote rejected] lint -> lint\n  (refusing to allow a GitHub App)";
    for quote in [
        "refusing to allow",
        "LINT (refusing  to",
        "[remote rejected] … (refusing … App)",
        "… lint …",
    ] {
        assert!(Quotation::of(quote).stands_in(text), "{quote}");
    }
    for quote in [
        "",
        " … ",
        "refusing … rejected",
        "allows",
        "lint … lint … lint",
    ] {
        assert!(!Quotation::of(quote).stands_in(text), "{quote}");
    }
}
