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
