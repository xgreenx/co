//! How the Markdown of a text is laid out for its reader.

use co_reader::{
    Layout,
    Look,
    Piece,
    Run,
};

const PLAIN: Look = Look {
    bold: false,
    italic: false,
    code: false,
};
const BOLD: Look = Look {
    bold: true,
    ..PLAIN
};

fn run(text: &str, look: Look) -> Run {
    Run {
        text: text.to_owned(),
        look,
    }
}

fn list(first: Option<u64>, depth: usize, points: &[&str]) -> Piece {
    Piece::List {
        first,
        depth,
        points: points.iter().map(|text| vec![run(text, PLAIN)]).collect(),
    }
}

#[test]
fn paragraphs_lists_and_marked_words_come_out_without_their_marks() {
    let text =
        "Two fees:\n- **The network's fee:** small.\n- _Ours:_ `0`.\n\nThat is\nall.";
    let layout = Layout::from(text);
    let italic = Look {
        italic: true,
        ..PLAIN
    };
    let code = Look {
        code: true,
        ..PLAIN
    };
    let pieces = [
        Piece::Paragraph(vec![run("Two fees:", PLAIN)]),
        Piece::List {
            first: None,
            depth: 0,
            points: vec![
                vec![run("The network's fee:", BOLD), run(" small.", PLAIN)],
                vec![
                    run("Ours:", italic),
                    run(" ", PLAIN),
                    run("0", code),
                    run(".", PLAIN),
                ],
            ],
        },
        Piece::Paragraph(vec![run("That is\nall.", PLAIN)]),
    ];
    assert_eq!(layout.pieces(), pieces);
    assert_eq!(
        layout.to_string(),
        "Two fees:\n- The network's fee: small.\n- Ours: 0.\n\nThat is\nall."
    );
}

#[test]
fn a_list_in_a_list_stands_deeper_and_the_numbers_go_on() {
    let layout = Layout::from("3. Three\n   - in it\n4. Four\n5. Five");
    let pieces = [
        list(Some(3), 0, &["Three"]),
        list(None, 1, &["in it"]),
        list(Some(4), 0, &["Four", "Five"]),
    ];
    assert_eq!(layout.pieces(), pieces);
    assert_eq!(layout.to_string(), "3. Three\n  - in it\n4. Four\n5. Five");
}

#[test]
fn a_heading_is_a_bold_line_and_a_second_paragraph_stays_in_its_point() {
    let layout = Layout::from("# Fees\n- One\n\n  and more\n- Two\n\n---\n");
    let point = vec![run("One", PLAIN), run("\n", PLAIN), run("and more", PLAIN)];
    let pieces = [
        Piece::Paragraph(vec![run("Fees", BOLD)]),
        Piece::List {
            first: None,
            depth: 0,
            points: vec![point, vec![run("Two", PLAIN)]],
        },
    ];
    assert_eq!(layout.pieces(), pieces);
}

#[test]
fn a_line_after_a_deeper_list_stands_by_itself_and_a_list_begins_at_one() {
    let layout = Layout::from("0. Zero\n   - in it\n\n   after it");
    let pieces = [
        list(Some(1), 0, &["Zero"]),
        list(None, 1, &["in it"]),
        Piece::Paragraph(vec![run("after it", PLAIN)]),
    ];
    assert_eq!(layout.pieces(), pieces);
}

#[test]
fn what_is_no_mark_stays_as_it_was_written() {
    for text in [
        "2 * 3 * 4 is snake_case_name, 5 < 6 & <!channel> \\ too.",
        "<b>Bold</b> for a page.",
        "It costs $5 - or 6.",
    ] {
        assert_eq!(Layout::from(text).to_string(), text);
    }
}
