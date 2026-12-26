use std::{
    path::PathBuf,
    sync::mpsc::{
        self,
        RecvTimeoutError,
        TryRecvError,
    },
    thread,
    time::{
        Duration,
        Instant,
    },
};

use co_watch::watcher::{
    Input,
    Next,
    StopNotice,
    Watch,
};

#[test]
fn an_input_before_the_next_deadline_comes_first() {
    let mut watch = Watch::new();
    watch
        .deadlines()
        .set("ci", Instant::now() + Duration::from_secs(30));
    watch
        .sender()
        .send(Input::Changed(PathBuf::from("/t/events.jsonl")))
        .unwrap();
    assert_eq!(
        watch.next(),
        Some(Next::Input(Input::Changed(PathBuf::from(
            "/t/events.jsonl"
        ))))
    );
}

#[test]
fn a_deadline_that_passes_with_no_input_is_due() {
    let mut watch = Watch::new();
    watch
        .deadlines()
        .set("ci", Instant::now() + Duration::from_millis(20));
    watch
        .deadlines()
        .set("disk", Instant::now() + Duration::from_secs(600));
    assert_eq!(watch.next(), Some(Next::Due(vec!["ci"])));
}

#[test]
fn with_no_deadline_the_loop_waits_for_its_next_input() {
    let mut watch = Watch::<&str>::new();
    let sender = watch.sender();
    let (heard, next) = mpsc::channel();
    let waiting = thread::spawn(move || heard.send(watch.next()).unwrap());
    assert_eq!(
        next.recv_timeout(Duration::from_millis(50)),
        Err(RecvTimeoutError::Timeout),
        "nothing to hear yet"
    );
    sender.send(Input::Exited(7)).unwrap();
    assert_eq!(next.recv().unwrap(), Some(Next::Input(Input::Exited(7))));
    waiting.join().unwrap();
}

#[test]
fn a_source_that_panics_tells_the_loop() {
    let mut watch = Watch::<&str>::new();
    let notice = StopNotice::new("kernel", watch.sender());
    let panicking = thread::spawn(move || {
        let poisoned = true;
        if poisoned {
            panic!("the listener's state is broken");
        }
        notice.withdraw();
    });
    assert!(panicking.join().is_err());
    assert_eq!(watch.next(), Some(Next::Input(Input::Stopped("kernel"))));
}

#[test]
fn a_source_stopped_as_asked_tells_nothing() {
    let (sender, inputs) = mpsc::channel();
    StopNotice::new("kernel", sender).withdraw();
    assert_eq!(inputs.try_recv(), Err(TryRecvError::Disconnected));
}
