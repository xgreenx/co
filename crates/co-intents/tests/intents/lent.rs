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
