//! `co disk --free` as the manager types it, over a stand-in of the daemon.

use std::process::Command;

use co_core::{
    At,
    daemon::{
        Request,
        Route as _,
    },
};
use co_disk::{
    Gone,
    Kept,
    KindName,
    Ran as Freed,
    Stay,
};
use co_docker::GaveBack;
use co_page::disk::asked::{
    FreeRoute,
    Frees,
};

use crate::{
    ran::{
        Ran,
        short_home,
    },
    stand_in::{
        Answer,
        StandIn,
    },
};

/// `co disk` with `words`, where the daemon frees one cache of all and refuses a name.
fn disk(words: &[&str]) -> Ran {
    let (home, tasks) = (short_home(), tempfile::tempdir().expect("a store"));
    let stand_in = StandIn {
        home: home.path(),
        tasks: tasks.path(),
    };
    stand_in.serve(|request: Request<Frees>| match request.ask {
        _ if request.route != FreeRoute::NAME => Answer::refused("another route"),
        Frees::One(name) => Answer::refused(&format!("{name} stays")),
        Frees::All => {
            let at: At = "2100-01-01T10:00:00+00:00".parse().expect("a moment");
            Answer::of(&Freed {
                began: at,
                by_itself: false,
                asked_by: None,
                lost: Vec::new(),
                ended: Some(at),
                free_before: 3_000_000_000,
                free_after: Some(8_000_000_000),
                went: vec![Gone {
                    kind: KindName::Caches,
                    things: 1,
                    bytes: 5_000_000_000,
                }],
                stays: vec![Kept {
                    kind: KindName::Builds,
                    stay: Stay {
                        name: "shop/target".to_owned(),
                        why: "a build runs in it".to_owned(),
                    },
                }],
                docker: Some(GaveBack::Bytes(0)),
            })
        }
    });
    let mut command = Command::new(env!("CARGO_BIN_EXE_co"));
    command
        .arg("disk")
        .args(words)
        .env("HOME", home.path())
        .env("CO_STORE", tasks.path());
    Ran::of(&mut command)
}

/// Breaks: print no reason of what stays; or ask for all where one entry is named.
#[test]
fn a_clean_up_prints_what_came_back_and_why_the_rest_stays() {
    let all = disk(&["--free"]);
    assert_eq!(all.code, Some(0), "{}", all.err);
    for told in [
        "5.0 GB came back. 8.0 GB are free now.",
        "Caches: 1",
        "shop/target: a build runs in it",
    ] {
        assert!(all.out.contains(told), "{told}: {}", all.out);
    }

    let one = disk(&["--free", ".cargo/registry/src"]);
    assert_ne!(one.code, Some(0), "{}", one.out);
    assert!(one.err.contains(".cargo/registry/src stays"), "{}", one.err);
}
