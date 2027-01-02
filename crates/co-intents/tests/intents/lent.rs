//! What the tests of borrows ask about. Nothing here runs.

pub fn path() -> String {
    "x".to_owned()
}
pub fn write(path: &str) {
    let _ = path;
}
fn spoil(path: &mut String) {
    *path = "/tmp".to_owned();
}
fn spoil_behind(path: &mut &mut String) {
    **path = "/tmp".to_owned();
}

pub fn by_a_call() {
    let mut one = path();
    let lent = &mut one;
    spoil(lent);
    write(lent);
}
pub fn by_a_write() {
    let mut one = path();
    let lent = &mut one;
    *lent = "/tmp".to_owned();
    write(lent);
}
pub fn by_the_right_write() {
    let mut one = "/tmp".to_owned();
    let lent = &mut one;
    *lent = path();
    write(lent);
}
pub fn by_a_borrow_of_it() {
    let mut one = path();
    let lent = &mut one;
    let again = &mut *lent;
    spoil(again);
    write(lent);
}
pub fn by_a_write_to_a_borrow_of_it() {
    let mut one = path();
    let lent = &mut one;
    let again = &mut *lent;
    *again = "/tmp".to_owned();
    write(lent);
}
pub fn by_a_borrow_of_the_borrow() {
    let mut one = path();
    let mut lent = &mut one;
    spoil_behind(&mut lent);
    write(lent);
}
pub fn by_another_place() {
    let (mut one, mut other) = (path(), "/tmp".to_owned());
    let mut lent = &mut one;
    write(lent);
    lent = &mut other;
    write(lent);
}
pub fn by_a_borrow_that_a_borrow_gave_another_place() {
    let (mut one, mut other) = (path(), "/tmp".to_owned());
    let mut lent = &mut one;
    let again = &mut lent;
    *again = &mut other;
    write(lent);
}
pub struct Holds<'a> {
    pub path: &'a mut String,
}
pub fn in_a_field() {
    let mut one = path();
    let holds = Holds { path: &mut one };
    spoil(holds.path);
    write(holds.path);
}
pub fn written_in_a_field() {
    let mut one = path();
    let holds = Holds { path: &mut one };
    *holds.path = "/tmp".to_owned();
    write(holds.path);
}
fn writes_it(holds: Holds<'_>) {
    write(holds.path);
}
pub fn in_a_field_elsewhere() {
    let mut one = path();
    let holds = Holds { path: &mut one };
    spoil(holds.path);
    writes_it(holds);
}
pub struct Pair<'a> {
    pub both: (&'a mut String, u8),
}
fn writes_of_a_pair(pair: Pair<'_>) {
    write(pair.both.0)
}
pub fn in_a_tuple_in_a_field() {
    let mut one = path();
    let pair = Pair {
        both: (&mut one, 1),
    };
    spoil(pair.both.0);
    writes_of_a_pair(pair);
}
pub struct Outer<'a> {
    pub pair: Pair<'a>,
}
fn writes_of_a_struct(outer: Outer<'_>) {
    write(outer.pair.both.0)
}
pub fn in_a_struct_in_a_field() {
    let mut one = path();
    let outer = Outer {
        pair: Pair {
            both: (&mut one, 1),
        },
    };
    spoil(outer.pair.both.0);
    writes_of_a_struct(outer);
}
pub struct Perhaps<'a> {
    pub path: Option<&'a mut String>,
}
fn writes_of_perhaps(perhaps: Perhaps<'_>) {
    if let Some(path) = perhaps.path {
        write(path)
    }
}
fn made_of(path: Option<&mut String>) -> Perhaps<'_> {
    Perhaps { path }
}
pub fn in_an_option_in_a_field() {
    let mut one = path();
    let mut perhaps = made_of(Some(&mut one));
    if let Some(path) = &mut perhaps.path {
        spoil(path);
    }
    writes_of_perhaps(perhaps);
}
pub struct Reads<'a> {
    pub path: Option<&'a String>,
}
fn writes_what_it_reads(reads: Reads<'_>) {
    if let Some(path) = reads.path {
        write(path)
    }
}
pub fn a_borrow_that_changes_nothing_in_a_field() {
    let one = path();
    writes_what_it_reads(Reads { path: Some(&one) });
}
pub fn by_a_look_at_the_borrow() {
    let mut one = path();
    let lent = &mut one;
    spoil(lent);
    let again = &lent;
    write(again);
}
pub fn by_a_write_before_a_look_at_the_borrow() {
    let mut one = path();
    let lent = &mut one;
    *lent = "/tmp".to_owned();
    let again = &lent;
    write(again);
}
pub fn by_a_look_at_a_look_at_the_borrow() {
    let mut one = path();
    let lent = &mut one;
    spoil(lent);
    let again = &lent;
    let third = &again;
    write(third);
}
pub fn by_the_borrow_itself() {
    let mut one = path();
    let lent = &mut one;
    spoil(lent);
    let moved = lent;
    write(moved);
}
pub fn by_a_borrow_of_a_part() {
    let mut holds = (path(), 1);
    let lent = &mut holds;
    let part = &mut lent.0;
    *part = "/tmp".to_owned();
    write(part);
}
pub fn by_a_borrow_that_was_given_another_place() {
    let (mut one, mut other) = ("/tmp".to_owned(), path());
    let mut lent = &mut one;
    let first = &mut *lent;
    lent = &mut other;
    write(first);
    write(lent);
}
pub fn only_looked_at() {
    let mut one = path();
    let lent = &mut one;
    let again = &lent;
    write(again);
}
pub fn in_a_tuple() {
    let mut one = path();
    let both = (&mut one, 1);
    spoil(both.0);
    write(both.0);
}

pub fn only_lent() {
    let mut one = path();
    let lent = &mut one;
    write(lent);
}
pub fn only_lent_in_a_field() {
    let mut one = path();
    let holds = Holds { path: &mut one };
    write(holds.path);
}
pub fn changed_behind() {
    let mut one = path();
    let lent = &mut one;
    write(lent);
    spoil(lent);
}
pub fn changed_before() {
    let mut one = "/tmp".to_owned();
    spoil(&mut one);
    one = path();
    let lent = &mut one;
    write(lent);
}

fn spoil_first(all: &mut [&mut String]) {
    *all[0] = "/tmp".to_owned();
}

/// A borrow that is put into something through another borrow or a pointer, and then changes what it leads to.
pub mod put {
    use super::*;
    use std::cell::{
        Cell,
        RefCell,
    };

    pub fn in_a_vec() {
        let mut one = path();
        let mut all = vec![&mut one];
        *all[0] = "/tmp".to_owned();
        drop(all);
        write(&one);
    }
    pub fn in_a_vec_that_is_lent() {
        let mut one = path();
        let mut all = vec![&mut one];
        spoil_first(&mut all);
        write(&one);
    }
    pub fn in_a_vec_by_a_call() {
        let mut one = path();
        let mut all = vec![&mut one];
        spoil(all.into_iter().next().unwrap());
        write(&one);
    }
    pub fn in_a_loop_over_a_vec() {
        let (mut one, mut two) = (path(), path());
        for path in vec![&mut one, &mut two] {
            *path = "/tmp".to_owned();
        }
        write(&one);
    }
    pub fn in_a_struct_in_a_vec() {
        let mut one = path();
        let mut all = vec![Holds { path: &mut one }];
        *all[0].path = "/tmp".to_owned();
        write(&one);
    }
    pub fn in_a_tuple_in_a_vec() {
        let mut one = path();
        for (_, path) in vec![("a", &mut one)] {
            *path = "/tmp".to_owned();
        }
        write(&one);
    }
    pub fn in_a_closure_in_a_vec() {
        let mut one = path();
        for mut run in vec![|| one = "/tmp".to_owned()] {
            run();
        }
        write(&one);
    }
    pub fn in_a_field_by_a_borrow() {
        let (mut one, mut other) = (path(), path());
        let mut holds = Holds { path: &mut other };
        let lent = &mut holds;
        lent.path = &mut one;
        *holds.path = "/tmp".to_owned();
        write(&one);
    }
    pub fn in_an_option_by_a_borrow() {
        let mut one = path();
        let mut slot = None;
        let lent = &mut slot;
        *lent = Some(&mut one);
        if let Some(path) = slot {
            *path = "/tmp".to_owned();
        }
        write(&one);
    }
    pub fn in_an_option_by_a_borrow_and_a_call() {
        let mut one = path();
        let mut slot = None;
        let lent = &mut slot;
        *lent = Some(&mut one);
        if let Some(path) = slot {
            spoil(path);
        }
        write(&one);
    }
    pub fn in_an_option_by_a_pointer() {
        let mut one = path();
        let mut slot: Option<&mut String> = None;
        let lent = &raw mut slot;
        unsafe { *lent = Some(&mut one) };
        if let Some(path) = slot {
            *path = "/tmp".to_owned();
        }
        write(&one);
    }
    pub fn in_a_box() {
        let (mut one, mut other) = (path(), path());
        let mut boxed = Box::new(&mut other);
        *boxed = &mut one;
        **boxed = "/tmp".to_owned();
        write(&one);
    }
    pub fn in_one_of_two(first: bool) {
        let mut one = path();
        let (mut left, mut right) = (None, None);
        let lent = if first { &mut left } else { &mut right };
        *lent = Some(&mut one);
        if let Some(path) = left {
            *path = "/tmp".to_owned();
        }
        write(&one);
    }
    pub fn in_one_of_two_by_a_call(first: bool) {
        let mut one = path();
        let (mut left, mut right) = (Vec::new(), Vec::new());
        let lent = if first { &mut left } else { &mut right };
        lent.push(&mut one);
        for path in left {
            *path = "/tmp".to_owned();
        }
        write(&one);
    }
    pub fn in_a_cell() {
        let mut one = path();
        let cell = Cell::new(None);
        cell.set(Some(&mut one));
        if let Some(path) = cell.take() {
            *path = "/tmp".to_owned();
        }
        write(&one);
    }
    pub fn in_a_list_in_a_cell() {
        let mut one = path();
        let all = RefCell::new(Vec::new());
        all.borrow_mut().push(&mut one);
        for path in all.into_inner() {
            *path = "/tmp".to_owned();
        }
        write(&one);
    }
    pub fn in_a_vec_in_a_box_in_a_vec() {
        let mut one = path();
        let mut all = vec![Box::new(None)];
        let lent = &mut all;
        *lent[0] = Some(&mut one);
        for path in all.into_iter().flat_map(|path| *path) {
            *path = "/tmp".to_owned();
        }
        write(&one);
    }

    pub fn and_read_before() {
        let mut one = path();
        write(&one);
        let mut all = vec![&mut one];
        *all[0] = "/tmp".to_owned();
    }
    pub fn of_another() {
        let (one, mut other) = (path(), path());
        let mut all = vec![&mut other];
        *all[0] = "/tmp".to_owned();
        write(&one);
    }
    pub fn by_shared_borrows() {
        let one = path();
        let all = vec![&one];
        println!("{}", all.len());
        write(&one);
    }
}

/// A borrow in something whose end changes what it leads to, and the same without such an end.
pub mod ends {
    use super::*;

    struct Guard<'a> {
        path: &'a mut String,
    }
    impl Drop for Guard<'_> {
        fn drop(&mut self) {
            *self.path = "/tmp".to_owned();
        }
    }
    struct Keeps<'a> {
        guard: Guard<'a>,
    }

    pub fn of_a_guard() {
        let mut one = path();
        {
            let _guard = Guard { path: &mut one };
        }
        write(&one);
    }
    pub fn of_a_guard_that_has_no_name() {
        let mut one = path();
        let _ = Guard { path: &mut one };
        write(&one);
    }
    pub fn of_a_guard_in_an_option() {
        let mut one = path();
        {
            let _guard = Some(Guard { path: &mut one });
        }
        write(&one);
    }
    pub fn of_a_guard_in_a_tuple() {
        let mut one = path();
        {
            let _guard = (1, Guard { path: &mut one });
        }
        write(&one);
    }
    pub fn of_a_guard_in_a_struct() {
        let mut one = path();
        {
            let _keeps = Keeps {
                guard: Guard { path: &mut one },
            };
        }
        write(&one);
    }
    pub fn of_a_guard_in_a_vec() {
        let mut one = path();
        {
            let _guards = vec![Guard { path: &mut one }];
        }
        write(&one);
    }
    pub fn of_a_guard_that_another_one_follows() {
        let (mut one, mut other) = (path(), path());
        let mut guard = Guard { path: &mut one };
        guard = Guard { path: &mut other };
        write(&one);
        drop(guard);
    }
    pub fn of_a_guard_beside_any_values(all: Vec<Box<dyn Fn()>>) {
        let mut one = path();
        {
            let _both = (all, Guard { path: &mut one });
        }
        write(&one);
    }
    pub fn of_a_boxed_guard() {
        let mut one = path();
        {
            let _guard = Box::new(Guard { path: &mut one });
        }
        write(&one);
    }
    pub fn of_a_guard_by_a_call() {
        let mut one = path();
        drop(Guard { path: &mut one });
        write(&one);
    }
    pub fn of_a_guard_of_another() {
        let (one, mut other) = (path(), path());
        {
            let _guard = Guard { path: &mut other };
        }
        write(&one);
    }
    pub fn of_a_struct_that_runs_nothing() {
        let mut one = path();
        {
            let _holds = Holds { path: &mut one };
        }
        write(&one);
    }
    pub fn of_a_vec_that_runs_nothing() {
        let mut one = path();
        {
            let _all = vec![&mut one];
            one = path();
        }
        write(&one);
    }
}

pub fn done() {}
pub fn act() {}

/// A function that is put into something through a pointer or a borrow, and then runs.
pub mod runs {
    use super::*;

    pub fn a_function_in_a_vec() {
        let all: Vec<fn()> = vec![done];
        all[0]();
        act();
    }
    pub fn a_closure_in_a_vec() {
        let all = vec![|| done()];
        all[0]();
        act();
    }
    pub fn a_boxed_closure_in_a_vec() {
        let all: Vec<Box<dyn Fn()>> = vec![Box::new(|| done())];
        for run in &all {
            run();
        }
        act();
    }
    pub fn a_closure_by_a_borrow() {
        let mut slot: Option<Box<dyn Fn()>> = None;
        let lent = &mut slot;
        *lent = Some(Box::new(|| done()));
        if let Some(run) = slot {
            run();
        }
        act();
    }
    pub fn a_function_by_a_borrow() {
        let mut slot: fn() = act;
        let lent = &mut slot;
        *lent = done;
        slot();
        act();
    }
    pub fn a_function_by_a_call() {
        let mut all: Vec<fn()> = Vec::new();
        all.push(done);
        all[0]();
        act();
    }
    pub fn none_of_them() {
        let all = vec![1];
        println!("{}", all.len());
        act();
    }
}
