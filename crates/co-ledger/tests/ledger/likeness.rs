//! Which of many texts ask for much the same: a real pair that did, sentences that a whole list shares, and texts that share
//! too little.

use co_ledger::Likeness;

/// Two pieces of work that each brought a counter of the programs started and the bytes read.
const COUNTED_IN_TESTS: &[&str] = &[
    "The stand-ins that the tests already use for GitHub, git and the store count what is asked of them: calls, programs started, files and bytes read.",
    "One table of the tests runs each command, each duty of the daemon, each hook and a start of the daemon on a made-up store with 10 and with 300 tasks and requests, twice in a row: the counts of the second size may exceed the first only where the table says so with a reason, and a second run or a restart asks nothing again that can't have changed.",
    "A new command, duty or hook without a line in the table is red.",
    "Counts, no times, so a busy machine changes nothing.",
    "An existing breach stands in the table with its number and may only fall.",
];
const COUNTED_IN_USE: &[&str] = &[
    "What tests with made-up data miss shows in use.",
    "For each hour and each part of the daemon: processor time, its own and its children's, bytes read, programs started, calls to GitHub; for each command its middle and slowest time.",
    "A version's first full hour is set against the same measure of the version before, per event handled and not per hour, since the load changes: a part that costs clearly more is told to the developer who changed it, with both numbers.",
    "One command shows the table, and what is worst stands first.",
];
/// Pieces of work on other things.
const OTHERS: &[&[&str]] = &[
    &[
        "The menu of the page opens with one press on a phone, and closes with the next.",
        "Its entries stand in the order that the reader gave them.",
        "Each entry says in a few words where it leads, and a blind reader hears the same words.",
        "A new entry comes last until somebody moves it.",
    ],
    &[
        "A letter that nobody opened for a week is read out by the porter.",
        "The porter writes down who heard it.",
        "Letters with a black border go to the family at once, whatever the hour.",
        "Parcels wait in the cellar, sorted by street and by weight.",
    ],
    &[
        "The lamp in the hall goes out once the last guest has left.",
        "A guest who comes back finds it lit within a second.",
        "In summer it stays dark until nine, in winter until five.",
        "A broken bulb is replaced by the caretaker on the same evening.",
    ],
    &[
        "A key that was lent stands in the book with its borrower and the day.",
        "The book names each key that is late.",
        "Whoever loses one pays for a new lock and tells the neighbours.",
        "The cellar and the attic share a key, the garden has its own.",
    ],
    &[
        "The bread is baked before the shop opens, and what is left at noon costs half.",
        "The baker counts the loaves at night.",
        "Rye takes three hours and wheat two, so the oven is never empty.",
        "On Sundays the shop sells cake alone, and the queue goes round the corner.",
    ],
    &[
        "A picture on the page is shown small first and whole after a press.",
        "It keeps its place while it loads.",
        "Below it stands who took it and where, in small grey letters.",
        "An old browser gets a smaller one that needs no script.",
    ],
];

fn text(sentences: &[&str]) -> Vec<String> {
    sentences.iter().map(|one| (*one).to_owned()).collect()
}

/// `texts`, with [`OTHERS`] behind them.
fn among_others(texts: &[&[&str]]) -> Likeness {
    let texts: Vec<Vec<String>> =
        texts.iter().chain(OTHERS).map(|one| text(one)).collect();
    Likeness::of(&texts)
}

/// Break: ask for a greater share of the words, and two pieces that build the same counter are not told of each other.
#[test]
fn two_pieces_that_need_the_same_counter_are_near() {
    let texts = among_others(&[COUNTED_IN_TESTS, COUNTED_IN_USE]);
    assert_eq!(texts.near(1), [0]);
}

/// Break: take the nearest text whatever it shares.
#[test]
fn a_text_on_another_thing_is_near_none() {
    let texts = among_others(&[COUNTED_IN_TESTS]);
    for place in 0..=OTHERS.len() {
        assert_eq!(texts.near(place), [0; 0], "{place}");
    }
}

/// The sentences of one list, which differ in a number at most, with one of its own for each text.
fn listed(own: &str, number: u8) -> Vec<String> {
    let rule = format!(
        "By the list of {number} December every finding of our checker in the repository is mended, and nothing that the \
         program does changes with it."
    );
    vec![own.to_owned(), rule]
}

/// Breaks: count a sentence that a whole list was given; or take two that differ in a number for two sentences.
#[test]
fn a_sentence_that_three_texts_hold_brings_none_near() {
    let own = [
        "The garden gate gets a new hinge.",
        "Soup is served from noon.",
        "The clock strikes the quarters.",
    ];
    let texts = |many: usize| -> Vec<Vec<String>> {
        let listed = own.into_iter().zip(1..).map(|(own, day)| listed(own, day));
        let others = OTHERS.iter().map(|one| text(one));
        listed.take(many).chain(others).collect()
    };
    assert_eq!(Likeness::of(&texts(2)).near(0), [1]);
    assert_eq!(Likeness::of(&texts(3)).near(0), [0; 0]);
}

/// Break: go by the share alone, and two short texts are near for a few words.
#[test]
fn a_few_shared_words_bring_none_near() {
    let short: &[&str] = &["The porter reads the late letters aloud."];
    let other: &[&str] = &["The porter burns the late letters."];
    assert_eq!(among_others(&[short, other]).near(0), [0; 0]);
}
