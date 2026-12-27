//! co-growth's suite: which counts a line lets pass, and what a counter hears.

use std::{
    io::{
        Read as _,
        Write as _,
    },
    net::{
        SocketAddr,
        TcpListener,
        TcpStream,
    },
    thread,
};

use co_growth::{
    Counter,
    Counts,
    Grows,
    Line,
    Sizes,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum What {
    Calls,
    Queries,
}

/// One call for all at the first run, a query for each at both.
const PRICES: Line<What> = Line {
    of: "prices",
    first: &[
        Grows {
            what: What::Calls,
            each: 0,
            why: "one call for all",
        },
        EACH,
    ],
    again: &[EACH],
};

const EACH: Grows<What> = Grows {
    what: What::Queries,
    each: 1,
    why: "breach: a query for each price",
};

fn counts(calls: u64, queries: u64) -> Counts<What> {
    let counted = [(What::Calls, calls), (What::Queries, queries)];
    counted
        .into_iter()
        .filter(|(_, count)| *count > 0)
        .collect()
}

fn faults(few: [(u64, u64); 2], many: [(u64, u64); 2]) -> Vec<String> {
    let of = |runs: [(u64, u64); 2]| runs.map(|(calls, queries)| counts(calls, queries));
    PRICES.broken(Sizes::DEFAULT, &of(few), &of(many))
}

/// Break: let a kind grow by less than its line says, and a mend leaves the old number standing.
#[test]
fn a_line_names_the_growth_exactly() {
    assert_eq!(
        faults([(1, 11), (0, 10)], [(1, 301), (0, 300)]),
        [] as [&str; 0]
    );
    assert_eq!(
        faults([(1, 1), (0, 10)], [(1, 1), (0, 300)]),
        [
            "Queries grow by 0 for each, from 1 to 1; the line says 1: breach: a query for each price"
        ]
    );
    assert_eq!(
        faults([(10, 10), (0, 10)], [(300, 300), (0, 300)]),
        ["Calls grow by 1 for each, from 10 to 300; the line says 0: one call for all"]
    );
    // Asked for in pages of a hundred: three calls more over 290 things.
    assert_eq!(faults([(1, 10), (0, 10)], [(4, 300), (0, 300)]).len(), 1);
}

#[test]
fn a_repeat_asks_only_for_what_its_line_names() {
    assert_eq!(
        faults([(1, 10), (1, 10)], [(1, 300), (1, 300)]),
        ["again: Calls: 1, though nothing changed"]
    );
}

/// Break: take a count of nothing for a piece that asks for nothing, and a counter that hears nothing passes each line.
#[test]
fn a_kind_that_a_line_names_has_to_be_counted() {
    assert_eq!(
        faults([(0, 10), (0, 10)], [(0, 300), (0, 300)]),
        ["Calls: none was counted, though the line names it"]
    );
}

#[test]
#[should_panic(expected = "prices")]
fn a_broken_line_fails_the_test_by_its_piece() {
    PRICES.holds_first(Sizes::DEFAULT, &counts(1, 1), &counts(1, 1));
}

/// Calls of the server at `at`, one after the other.
fn call(at: SocketAddr, times: usize) {
    for _ in 0..times {
        let mut stream = TcpStream::connect(at).expect("the server");
        stream.write_all(b"GET / HTTP/1.1\r\n\r\n").expect("a call");
        stream.read_to_end(&mut Vec::new()).expect("an answer");
    }
}

/// The stand-in server counts on its own thread, whatever client calls it.
#[test]
fn a_stand_in_server_counts_the_calls_it_gets() {
    let counter = Counter::default();
    let server = TcpListener::bind("127.0.0.1:0").expect("a port");
    let at = server.local_addr().expect("its address");
    let counting = counter.clone();
    thread::spawn(move || {
        for stream in server.incoming() {
            let mut stream = stream.expect("a call");
            stream.read_exact(&mut [0; 18]).expect("the call's text");
            counting.add(What::Calls, 1);
            stream
                .write_all(
                    b"HTTP/1.1 200 OK\r\ncontent-length: 0\r\nconnection: close\r\n\r\n",
                )
                .expect("an answer");
        }
    });
    call(at, 3);
    assert_eq!(counter.take(), counts(3, 0));
    call(at, 1);
    assert_eq!(counter.take(), counts(1, 0), "a take begins anew");
}

/// Break: count each event, and a program's own lines are queries.
#[test]
fn only_events_of_sqlx_are_queries_and_only_while_counted() {
    let counter = Counter::default();
    let query = || tracing::debug!(target: "sqlx::query", "SELECT 1");
    let counting = counter.queries(What::Queries);
    query();
    query();
    tracing::info!("the program's own line");
    drop(counting);
    query();
    assert_eq!(counter.take(), counts(0, 2));
}
