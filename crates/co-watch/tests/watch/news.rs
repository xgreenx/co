//! What has a duty look before its time.

use std::{
    sync::{
        Arc,
        atomic::{
            AtomicU64,
            Ordering,
        },
        mpsc,
    },
    thread,
};

use co_messages::messages::{
    mailroom::Mailroom,
    room::Room,
};
use co_watch::duty::{
    News as _,
    news::{
        Bell,
        CountNews,
    },
};

use crate::moves::room;

/// Breaks: keep each ring, and a duty looks as often as it was rung; or let a second one wait on the bell.
#[test]
fn many_rings_are_one_look_for_the_one_who_took_the_bell() {
    let (bell, rung) = Bell::hung();
    for _ in 0..3 {
        bell.ring();
    }
    let mut news = rung.taken().expect("nobody took it");
    assert!(rung.clone().taken().is_none());
    news.wait().expect("it rang");
    drop(bell);
    news.wait().expect_err("no ring is left, and none comes");
}

/// Breaks: end a wait at a wake that moved nothing it counts; or have the first wait last until something moves.
#[test]
fn a_wait_ends_once_its_count_is_another() {
    let folder = tempfile::tempdir().expect("a folder");
    let room = room(folder.path());
    let count = Arc::new(AtomicU64::new(7));
    let (looks, looked) = mpsc::channel();
    let counted = {
        let count = Arc::clone(&count);
        move |_: &Room, _: &Mailroom| {
            looks.send(()).expect("the test hears it");
            count.load(Ordering::SeqCst)
        }
    };
    CountNews::since(None, &room, counted.clone())
        .wait()
        .expect("the first");
    looked.recv().expect("its look");

    let mut moves = CountNews::since(Some(7), &room, counted);
    thread::scope(|scope| {
        let count = &*count;
        // It takes what counts with it, so a wait that ends too soon ends the looks as well.
        let waits = scope.spawn(move || {
            moves.wait().expect("it moved");
            count.load(Ordering::SeqCst)
        });
        for _ in 0..2 {
            looked.recv().expect("a look");
            room.wake();
        }
        looked
            .recv()
            .expect("a look after a wake that moved nothing");
        count.store(8, Ordering::SeqCst);
        room.wake();
        assert_eq!(waits.join().expect("the wait"), 8);
    });
}
