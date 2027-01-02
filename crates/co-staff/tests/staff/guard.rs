//! The service check: that `Guard::of` asks every address the process opens, waits for the ones that open a moment
//! late, faults a changed set, a failed finder, an unreadable port and one beyond loopback, and treats a process
//! that closes its ports as it exits as `Gone`, not a fault; and that `probe` reads a port's status over plain HTTP.
//! The finder itself (`lsof`) is tested under `macos`, since only macOS runs it.

use std::{
    cell::{
        Cell,
        RefCell,
    },
    collections::BTreeMap,
    io::{
        self,
        Read as _,
        Write as _,
    },
    net::{
        SocketAddr,
        TcpListener,
    },
    thread,
    time::Duration,
};

use co_adapters::Ask;
use co_staff::harness::guard::{
    self,
    Answer,
    Guard,
};

/// The stand-in request a probe carries in these tests; no test's outcome turns on its contents.
fn ask() -> Ask {
    Ask {
        path: "/probe/read".to_owned(),
        body: "{}".to_owned(),
        headers: BTreeMap::new(),
    }
}

/// A window wide enough that no test waits on it; the closures decide each outcome.
const WIDE: Duration = Duration::from_secs(1);

/// A loopback address on `port`, the shape the finder returns.
fn addr(port: u16) -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], port))
}

/// Every address refusing a tokenless request is sound, and each is asked exactly once.
#[test]
fn every_port_that_refuses_its_token_is_sound() {
    let probed = Cell::new(0_usize);
    let guard = Guard::of(
        2,
        WIDE,
        || Ok(vec![addr(9001), addr(9002)]),
        || true,
        |_| {
            probed.set(probed.get() + 1);
            Answer::Refused
        },
    );

    assert_eq!(guard, Guard::Sound);
    assert_eq!(probed.get(), 2, "every port is asked");
}

/// A port that opens a moment after the first is still asked: the check waits for the declared count.
#[test]
fn a_port_that_opens_late_is_still_asked() {
    let looks = Cell::new(0_usize);
    let probed = RefCell::new(Vec::new());
    let guard = Guard::of(
        2,
        WIDE,
        || {
            let n = looks.get();
            looks.set(n + 1);
            // The second port opens only on the second look.
            Ok(if n == 0 {
                vec![addr(9001)]
            } else {
                vec![addr(9001), addr(9002)]
            })
        },
        || true,
        |address| {
            probed.borrow_mut().push(address);
            Answer::Refused
        },
    );

    assert_eq!(guard, Guard::Sound);
    assert_eq!(
        *probed.borrow(),
        vec![addr(9001), addr(9002)],
        "both ports are asked"
    );
}

/// A port that answers without a token is a fault.
#[test]
fn a_port_that_answers_without_a_token_is_open() {
    let guard = Guard::of(
        1,
        WIDE,
        || Ok(vec![addr(9001)]),
        || true,
        |_| Answer::Open(200),
    );

    assert!(
        matches!(guard, Guard::Open(ref why) if why.contains("no token")),
        "{guard:?}"
    );
}

/// A port the check cannot read as HTTP, while the process runs on, is a fault, never a pass.
#[test]
fn a_port_the_check_cannot_read_is_open() {
    let guard = Guard::of(
        1,
        WIDE,
        || Ok(vec![addr(9001)]),
        || true,
        |_| Answer::Blind("connection reset".to_owned()),
    );

    assert!(
        matches!(guard, Guard::Open(ref why) if why.contains("could not be checked")),
        "{guard:?}"
    );
}

/// A refused connect while the process is exiting is its end, not a fault: a short read closes its ports a moment
/// before it exits, so a `Blind` probe once the process is gone is `Gone`.
#[test]
fn a_blind_probe_of_a_process_that_has_gone_is_gone() {
    let guard = Guard::of(
        1,
        WIDE,
        || Ok(vec![addr(9001)]),
        || false,
        |_| Answer::Blind("connection refused".to_owned()),
    );

    assert_eq!(guard, Guard::Gone);
}

/// A port that answered without a token stays a fault even as the process exits: an answer is not a normal close.
#[test]
fn an_answer_without_a_token_is_open_even_as_the_process_exits() {
    let guard = Guard::of(
        1,
        WIDE,
        || Ok(vec![addr(9001)]),
        || false,
        |_| Answer::Open(200),
    );

    assert!(
        matches!(guard, Guard::Open(ref why) if why.contains("no token")),
        "{guard:?}"
    );
}

/// A last look that only lost ports while the process is gone is its exit, not a fault.
#[test]
fn ports_lost_as_the_process_exits_is_gone() {
    let stage = Cell::new(0_usize);
    let guard = Guard::of(
        1,
        WIDE,
        || {
            Ok(if stage.get() == 0 {
                vec![addr(9001)]
            } else {
                Vec::new()
            })
        },
        || false,
        |_| {
            stage.set(1);
            Answer::Refused
        },
    );

    assert_eq!(guard, Guard::Gone);
}

/// A last look that lost ports while the process still runs is a fault: the set changed with no exit to explain it.
#[test]
fn ports_lost_while_the_process_runs_is_open() {
    let stage = Cell::new(0_usize);
    let guard = Guard::of(
        1,
        WIDE,
        || {
            Ok(if stage.get() == 0 {
                vec![addr(9001)]
            } else {
                Vec::new()
            })
        },
        || true,
        |_| {
            stage.set(1);
            Answer::Refused
        },
    );

    assert!(
        matches!(guard, Guard::Open(ref why) if why.contains("ports changed")),
        "{guard:?}"
    );
}

/// A port that listens beyond loopback is a fault: a command of another machine could reach it.
#[test]
fn a_port_beyond_loopback_is_open() {
    let guard = Guard::of(
        1,
        WIDE,
        || Ok(vec![SocketAddr::from(([0, 0, 0, 0], 9001))]),
        || true,
        |_| Answer::Refused,
    );

    assert!(
        matches!(guard, Guard::Open(ref why) if why.contains("beyond loopback")),
        "{guard:?}"
    );
}

/// A port that opens only after every declared one was asked is a fault, so a later release's port goes not unasked.
#[test]
fn a_port_that_opens_after_the_check_is_open() {
    let looks = Cell::new(0_usize);
    let guard = Guard::of(
        1,
        WIDE,
        || {
            let n = looks.get();
            looks.set(n + 1);
            // The extra port shows only on the re-check after the first was asked.
            Ok(if n == 0 {
                vec![addr(9001)]
            } else {
                vec![addr(9001), addr(9002)]
            })
        },
        || true,
        |_| Answer::Refused,
    );

    assert!(
        matches!(guard, Guard::Open(ref why) if why.contains("ports changed")),
        "{guard:?}"
    );
}

/// A port swapped for another between the asking and the re-check, the count the same, is a fault: the new one went
/// unasked.
#[test]
fn a_port_replaced_by_another_is_open() {
    let looks = Cell::new(0_usize);
    let guard = Guard::of(
        1,
        WIDE,
        || {
            let n = looks.get();
            looks.set(n + 1);
            // One port when asked, a different one on the re-check.
            Ok(if n == 0 {
                vec![addr(9001)]
            } else {
                vec![addr(9002)]
            })
        },
        || true,
        |_| Answer::Refused,
    );

    assert!(
        matches!(guard, Guard::Open(ref why) if why.contains("ports changed")),
        "{guard:?}"
    );
}

/// A finder that fails on the last look is a fault, never a pass, though every port asked refused.
#[test]
fn a_finder_that_fails_on_the_last_look_is_a_fault() {
    let looks = Cell::new(0_usize);
    let guard = Guard::of(
        1,
        WIDE,
        || {
            let n = looks.get();
            looks.set(n + 1);
            match n {
                0 => Ok(vec![addr(9001)]),
                _ => Err(io::Error::other("the finder broke on the last look")),
            }
        },
        || true,
        |_| Answer::Refused,
    );

    assert!(
        matches!(guard, Guard::Open(ref why) if why.contains("finder failed on the last look")),
        "{guard:?}"
    );
}

/// A process that exits before its ports show ran no command: the check is `Gone`, not a fault.
#[test]
fn a_process_that_exits_before_its_ports_is_gone() {
    let guard = Guard::of(2, WIDE, || Ok(Vec::new()), || false, |_| Answer::Refused);

    assert_eq!(guard, Guard::Gone);
}

/// A finder that fails is a fault, never a pass.
#[test]
fn a_finder_that_fails_is_a_fault() {
    let guard = Guard::of(
        1,
        WIDE,
        || Err(io::Error::other("the finder broke")),
        || true,
        |_| Answer::Refused,
    );

    assert!(
        matches!(guard, Guard::Open(ref why) if why.contains("finder failed")),
        "{guard:?}"
    );
}

/// Break: take a look that ran out of time for a fault, at the first look or at the last one.
#[test]
fn a_look_that_runs_out_of_time_is_taken_again() {
    for late in [0, 1] {
        let looks = Cell::new(0_usize);
        let guard = Guard::of(
            1,
            WIDE,
            || {
                let n = looks.replace(looks.get() + 1);
                match n == late {
                    true => Err(io::Error::from(io::ErrorKind::TimedOut)),
                    false => Ok(vec![addr(9001)]),
                }
            },
            || true,
            |_| Answer::Refused,
        );

        assert_eq!(guard, Guard::Sound, "look {late} ran out of time");
        assert_eq!(looks.get(), 3);
    }
}

/// Break: look again without an end, or pass a service whose ports nobody saw.
#[test]
fn a_finder_that_is_out_of_time_as_the_window_ends_is_a_fault() {
    let guard = Guard::of(
        1,
        Duration::ZERO,
        || Err(io::Error::from(io::ErrorKind::TimedOut)),
        || true,
        |_| Answer::Refused,
    );

    assert!(
        matches!(guard, Guard::Open(ref why) if why.contains("finder failed")),
        "{guard:?}"
    );
}

/// Too few ports within the window while the process runs on is a fault.
#[test]
fn too_few_ports_within_the_window_is_a_fault() {
    let guard = Guard::of(
        2,
        Duration::ZERO,
        || Ok(vec![addr(9001)]),
        || true,
        |_| Answer::Refused,
    );

    assert!(
        matches!(guard, Guard::Open(ref why) if why.contains("ports opened")),
        "{guard:?}"
    );
}

/// A port that answers `401` wants its token: the probe reads it as a refusal.
#[test]
fn a_port_that_asks_for_a_token_is_refused() {
    let (port, server) = answering("401 Unauthorized");

    let answer = guard::probe(addr(port), &ask());

    assert_eq!(answer, Answer::Refused);
    server.join().expect("the server thread");
}

/// A port that answers `200` without a token is read as open.
#[test]
fn a_port_that_answers_a_tokenless_request_is_open() {
    let (port, server) = answering("200 OK");

    let answer = guard::probe(addr(port), &ask());

    assert_eq!(answer, Answer::Open(200));
    server.join().expect("the server thread");
}

/// The port says nothing to a TLS greeting and keeps it open. Break: give the attempt over TLS all of the probe's time, and the
/// plain request never goes out.
#[test]
fn a_plain_port_that_stays_silent_on_a_tls_greeting_is_asked_plainly() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("a loopback socket");
    let port = listener.local_addr().expect("its address").port();
    let server = thread::spawn(move || {
        let (_greeted, _) = listener.accept().expect("the greeting");
        let (mut asked, _) = listener.accept().expect("the plain request");
        let mut scratch = [0_u8; 1024];
        let _ = asked.read(&mut scratch);
        let _ = asked.write_all(b"HTTP/1.1 401 Unauthorized\r\n\r\n");
    });

    let answer = guard::probe(addr(port), &ask());

    assert_eq!(answer, Answer::Refused);
    server.join().expect("the server thread");
}

/// A plain-HTTP responder on a loopback port that answers `status` to the first two connections the probe makes (one
/// for the TLS attempt it falls back from, one for the plain request), then returns.
fn answering(status: &'static str) -> (u16, thread::JoinHandle<()>) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("a loopback socket");
    let port = listener.local_addr().expect("its address").port();
    let server = thread::spawn(move || {
        for _ in 0..2 {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            let mut scratch = [0_u8; 1024];
            let _ = stream.read(&mut scratch);
            let answer = format!(
                "HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            );
            let _ = stream.write_all(answer.as_bytes());
        }
    });
    (port, server)
}
