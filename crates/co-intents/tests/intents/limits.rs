//! What the tests of comparisons and of crashes ask about. Nothing here runs.

use std::{
    ops::ControlFlow,
    time::Duration,
};

pub const MOST: usize = 4096;
pub const LEAST: usize = 16;
pub const WORKED_OUT: usize = 64 * 64;
pub const LONGEST: Duration = Duration::from_secs(9);

pub struct Head {
    pub length: usize,
    pub kind: Kind,
}
#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Plain,
    Packed,
}
pub struct Limits {
    pub most: usize,
}

pub fn take(length: usize) {
    let _ = length;
}
pub fn take_small(length: u32) {
    let _ = length;
}
pub fn take_head(head: &Head) {
    let _ = head;
}
pub fn wait(time: Duration) {
    let _ = time;
}
pub fn weigh(weight: f64) {
    let _ = weight;
}
pub fn limit() -> usize {
    7
}

pub mod bounded {
    use super::*;

    pub fn by_if(length: usize) {
        if length > MOST {
            return;
        }
        take(length);
    }
    pub fn by_if_inside(length: usize) {
        if length <= MOST {
            take(length);
        }
    }
    pub fn by_guard(length: usize) {
        match length {
            n if n <= MOST => take(n),
            _ => {}
        }
    }
    pub fn by_if_the_other_way_round(length: usize) {
        if !(MOST >= length) {
            return;
        }
        take(length);
    }
    pub fn by_a_smaller_number(length: usize) {
        if length < 100 {
            take(length);
        }
    }
    pub fn by_two(length: usize, least: usize) {
        if length > least && length < MOST {
            take(length);
        }
    }
    pub fn by_field(head: &Head) {
        if head.length > MOST {
            return;
        }
        take(head.length);
    }
    pub fn by_fixed() {
        take(16);
    }
    pub fn by_the_limit() {
        take(MOST);
    }
    pub fn by_min(length: usize) {
        take(length.min(MOST));
    }
    pub fn by_clamp(length: usize) {
        take(length.clamp(LEAST, MOST));
    }
    pub fn by_wider(length: u32) {
        let length = length as usize;
        if length > MOST {
            return;
        }
        take(length);
    }
    pub fn by_setting_it(length: usize) {
        let mut length = length;
        if length > MOST {
            length = MOST;
        }
        take(length);
    }
    fn inner(length: usize) {
        take(length);
    }
    pub fn by_caller(length: usize) {
        if length <= MOST {
            inner(length);
        }
    }
    pub fn by_count(all: &[u8]) {
        let mut length = 0;
        while length < limit_of(all) {
            if length < MOST {
                take(length);
            }
            length += 1;
        }
    }
    fn limit_of(all: &[u8]) -> usize {
        all.len()
    }
    pub fn by_loop(all: &[usize]) {
        for length in all {
            if *length > MOST {
                continue;
            }
            take(*length);
        }
    }
}

pub mod unbounded {
    use super::*;

    pub fn never(length: usize) {
        take(length);
    }
    pub fn the_wrong_side(length: usize) {
        if length > MOST {
            take(length);
        }
    }
    pub fn by_a_larger_number(length: usize) {
        if length < 5000 {
            take(length);
        }
    }
    pub fn on_one_way(length: usize, trusted: bool) {
        if !trusted && length > MOST {
            return;
        }
        take(length);
    }
    pub fn behind_it(length: usize) {
        take(length);
        if length > MOST {
            limit();
        }
    }
    pub fn copied_before(mut length: usize, other: usize) {
        let first = length;
        length = other;
        if length > MOST {
            return;
        }
        take(first);
    }
    pub fn fixed_too_large() {
        take(9999);
    }
    pub fn read(text: &str) {
        take(text.parse().unwrap_or(0));
    }
    pub fn found(all: &[usize]) {
        if let Some(length) = all.iter().copied().next() {
            take(length);
        }
    }
    pub fn counted(all: &[usize]) {
        let mut length = 0;
        for _ in all {
            length += 1;
        }
        take(length);
    }
    pub fn looks_up(all: &[usize], length: usize) {
        if all[length] <= MOST {
            take(length);
        }
    }
    fn inner(length: usize) {
        take(length);
    }
    pub fn one_caller_looks(length: usize) {
        if length <= MOST {
            inner(length);
        }
    }
    pub fn another_does_not(length: usize) {
        inner(length);
    }
}

pub mod untold {
    use super::*;

    pub fn by_a_cut_number(length: u64) {
        if length as u32 as usize <= MOST {
            take(length as usize);
        }
    }
    pub fn by_the_limit_squared(length: usize) {
        if length <= MOST * MOST {
            take(length);
        }
    }
    pub fn by_something_else(length: usize, limits: &Limits) {
        if length <= limits.most {
            take(length);
        }
    }
    pub fn changed_since(mut length: usize) {
        if length > MOST {
            return;
        }
        change(&mut length);
        take(length);
    }
    pub fn changed_in_a_loop(mut length: usize) {
        if length > MOST {
            return;
        }
        loop {
            take(length);
            length += 1;
        }
    }
    fn change(length: &mut usize) {
        *length += 1;
    }
    fn fits(length: usize) -> bool {
        length <= MOST
    }
    pub fn by_function(length: usize) {
        if fits(length) {
            take(length);
        }
    }
    fn refused(length: usize) -> Result<(), String> {
        if length > MOST {
            return Err("too long".to_owned());
        }
        Ok(())
    }
    pub fn by_result(length: usize) -> Result<(), String> {
        refused(length)?;
        take(length);
        Ok(())
    }
    pub fn kept(length: usize, other: bool) {
        let fits = length <= MOST && other;
        if fits {
            take(length);
        }
    }
    pub fn by_sum(length: usize) {
        if length + 4 <= MOST {
            take(length);
        }
    }
    pub fn in_closure(length: usize) -> impl Fn() {
        move || take(length)
    }
    pub async fn in_async(length: usize) {
        take(length);
    }
    pub fn by_then(length: usize) -> Option<()> {
        (length <= MOST).then_some(())?;
        take(length);
        None
    }
}

pub mod others {
    use super::*;

    pub fn small(length: u64) {
        if length <= 100 {
            take_small(length as u32);
        }
    }
    pub fn head_by_kind(head: &Head) {
        match head.kind {
            Kind::Plain => take_head(head),
            Kind::Packed => {}
        }
    }
    pub fn head_unseen(head: &Head) {
        take_head(head);
    }
    pub fn short_wait(time: Duration) {
        if time < LONGEST {
            wait(time);
        }
    }
    pub fn limited_wait(time: Duration) {
        if time > LONGEST {
            return;
        }
        wait(time);
    }
    pub fn long_wait(time: Duration) {
        wait(time);
    }
    pub fn weight_by_no(weight: f64) {
        if weight > 9.0 {
            return;
        }
        weigh(weight);
    }
    pub fn weight_by_yes(weight: f64) {
        if weight < 9.0 {
            weigh(weight);
        }
    }
}

pub mod crashes {
    use std::collections::HashMap;

    pub fn index_of_array(list: &[u8; 4], at: usize) -> u8 {
        list[at]
    }
    pub fn fixed_in_array(list: &[u8; 4]) -> u8 {
        list[3]
    }
    pub fn index_of_slice(list: &[u8], at: usize) -> u8 {
        if at > 2 {
            return 0;
        }
        list[at]
    }
    pub fn fixed_in_slice(list: &[u8]) -> u8 {
        list[3]
    }
    pub fn index_of_vec(list: &Vec<u8>, at: usize) -> u8 {
        list[at]
    }
    pub fn index_of_loop(list: &[u8]) -> u8 {
        let (mut at, mut sum) = (0, 0);
        while at < list.len() {
            sum ^= list[at];
            at += 1;
        }
        sum
    }
    pub fn set_in_vec(list: &mut Vec<u8>, at: usize) {
        list[at] = 1;
    }
    pub fn key_of_map(map: &HashMap<u8, u8>) -> u8 {
        map[&1]
    }
    pub fn slice_of_text(text: &str, at: usize) -> &str {
        &text[at..]
    }
    pub fn whole(list: &Vec<u8>) -> &[u8] {
        &list[..]
    }
    pub fn divides(all: u32, by: u32) -> u32 {
        all / by
    }
    pub fn divides_looked_at(all: u32, by: u32) -> u32 {
        if by == 0 { 0 } else { all % by }
    }
    pub fn halves(all: u32) -> u32 {
        all / 2 + all % 3
    }
    pub fn adds(one: u32, other: u32) -> u32 {
        one + other
    }
    pub fn adds_fixed() -> usize {
        64 * 1024 * 1024
    }
    pub fn turns(one: i32) -> i32 {
        -one
    }
    pub const ADDED: [usize; 1] = [super::LEAST + super::MOST];
    pub fn part(all: &[u8], at: usize) -> usize {
        ADDED[0] + usize::from(all[at])
    }
    pub fn rest_of(text: &str) -> &str {
        &text["head".len()..]
    }
    pub fn gets(list: &[u8], at: usize) -> Option<u8> {
        list.get(at).copied()
    }
}

pub struct Db;
impl Db {
    pub fn done(&self) -> bool {
        true
    }
    pub fn act(&self) {}
}
pub fn turned_case(db: &Db) {
    if !db.done() {
        return;
    }
    db.act();
}
pub fn turned_and_kept(db: &Db) {
    let open = !db.done();
    if open {
        db.act();
    }
}
pub fn answers_turned(done: bool) -> bool {
    !done
}
pub fn answers_compared(one: u32) -> bool {
    one < 3
}
pub fn flow(one: u32) -> ControlFlow<u32> {
    ControlFlow::Break(one)
}
