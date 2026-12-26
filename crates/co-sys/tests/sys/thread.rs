//! A thread below the process's others.

use std::thread;

use co_sys::ThisThread;
use libc::qos_class_t;

#[test]
fn a_lowered_thread_runs_in_the_utility_class_and_leaves_the_others_theirs() {
    let class = || {
        let (mut class, mut within) = (qos_class_t::QOS_CLASS_UNSPECIFIED, 0);
        // SAFETY: the call writes the class and the priority of the thread it names, this one, into two values of ours.
        let read = unsafe {
            libc::pthread_get_qos_class_np(
                libc::pthread_self(),
                &raw mut class,
                &raw mut within,
            )
        };
        assert_eq!(read, 0, "the thread's class does not read");
        class as u32
    };
    let before = class();
    let lowered = thread::spawn(move || {
        ThisThread::background().expect("the thread lowers itself");
        class()
    });
    let lowered = lowered.join().expect("the thread ends");
    assert_eq!(lowered, qos_class_t::QOS_CLASS_UTILITY as u32);
    assert_eq!(class(), before);
}
