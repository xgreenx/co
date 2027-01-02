//! Code that the tests' checks are asked of.

use std::cell::RefCell;

pub struct Home {
    pub root: String,
}

impl Home {
    pub fn path(&self) -> String {
        format!("{}/x", self.root)
    }
}

pub fn other_path() -> String {
    "other".to_owned()
}

pub struct Store;

impl Store {
    pub fn write(&self, path: &str) -> Result<u32, String> {
        Ok(path.len() as u32)
    }

    pub fn tip(&self) -> Result<u32, String> {
        Ok(1)
    }
}

pub fn checked(row: &str) -> Result<(), String> {
    if row.is_empty() {
        Err("empty".to_owned())
    } else {
        Ok(())
    }
}

/// Every call of `Store::write` but the last two stands in a function named for what it shows.
pub mod writes {
    use super::*;

    pub fn from_path(store: &Store, home: &Home) {
        store.write(&home.path()).ok();
    }

    pub fn from_fixed(store: &Store) {
        store.write("/tmp").ok();
    }

    pub fn from_one_of_two(store: &Store, home: &Home, first: bool) {
        let path = if first { home.path() } else { other_path() };
        store.write(&path).ok();
    }

    pub fn from_path_or_fixed(store: &Store, home: &Home, first: bool) {
        let path = if first {
            home.path()
        } else {
            "/tmp".to_owned()
        };
        store.write(&path).ok();
    }

    pub fn from_last_write(store: &Store, home: &Home) {
        let mut path = "/tmp".to_owned();
        store.tip().ok();
        path.clear();
        path = home.path();
        store.write(&path).ok();
    }

    pub fn from_loop(store: &Store, home: &Home) {
        let mut path = home.path();
        while path.len() < 9 {
            path = path.trim().to_owned();
        }
        store.write(&path).ok();
    }

    fn given(store: &Store, path: &str) {
        store.write(path).ok();
    }

    pub fn gives_path(store: &Store, home: &Home) {
        given(store, &home.path());
    }

    fn given_wrongly(store: &Store, path: &str) {
        store.write(path).ok();
    }

    pub fn gives_fixed(store: &Store, home: &Home) {
        given_wrongly(store, &home.path());
        given_wrongly(store, "/tmp");
    }

    pub fn from_nobody(store: &Store, path: &str) {
        store.write(path).ok();
    }

    fn second(_: &str, path: String) -> String {
        path
    }

    pub fn from_first_argument(store: &Store, home: &Home) {
        store.write(&second(&home.path(), "/tmp".to_owned())).ok();
    }

    pub fn in_closure(store: &Store, home: &Home) {
        let path = home.path();
        let write = || store.write(&path);
        write().ok();
    }

    pub fn in_loop_closure(store: &Store, paths: Vec<String>) {
        paths.iter().for_each(|path| {
            store.write(path).ok();
        });
    }

    pub fn from_cell(store: &Store, path: &RefCell<String>) {
        let path = path.borrow().clone();
        store.write(&path).ok();
    }
}

/// Fields that are set from a path everywhere, nowhere, and in one of two places.
pub mod fields {
    use super::*;

    pub struct Always {
        path: String,
    }

    pub struct Never {
        path: String,
    }

    pub struct Sometimes {
        path: String,
    }

    impl Always {
        pub fn new(home: &Home) -> Self {
            Self { path: home.path() }
        }

        pub fn always(&self, store: &Store) {
            store.write(&self.path).ok();
        }
    }

    impl Never {
        pub fn new() -> Self {
            Self {
                path: "/tmp".to_owned(),
            }
        }

        pub fn never(&self, store: &Store) {
            store.write(&self.path).ok();
        }
    }

    impl Sometimes {
        pub fn new(home: &Home) -> Self {
            Self { path: home.path() }
        }

        pub fn fixed() -> Self {
            Self {
                path: "/tmp".to_owned(),
            }
        }

        pub fn sometimes(&self, store: &Store) {
            store.write(&self.path).ok();
        }
    }
}

pub fn act() {}

/// Calls of `act`, before or behind `checked`.
pub mod acts {
    use super::*;

    pub fn behind(row: &str) -> Result<(), String> {
        checked(row)?;
        act();
        Ok(())
    }

    pub fn behind_ignored(row: &str) {
        let _ = checked(row);
        act();
    }

    pub fn before(row: &str) {
        act();
        checked(row).ok();
    }

    pub fn behind_on_one_way(row: &str, first: bool) {
        if first {
            checked(row).ok();
        }
        act();
    }

    fn checks(row: &str) {
        checked(row).ok();
    }

    pub fn behind_another(row: &str) {
        checks(row);
        act();
    }

    fn checks_some(row: &str) {
        if row.len() > 3 {
            checked(row).ok();
        }
    }

    pub fn behind_some(row: &str) {
        checks_some(row);
        act();
    }

    fn inner() {
        act();
    }

    pub fn outer(row: &str) {
        checked(row).ok();
        inner();
    }

    pub fn behind_closure(rows: &[String]) {
        rows.iter().for_each(|row| {
            checked(row).ok();
        });
        act();
    }

    pub fn behind_handed(rows: &[&str]) {
        rows.iter().copied().map(checked).count();
        act();
    }

    pub fn behind_given(row: &str, run: fn(&str)) {
        run(row);
        act();
    }

    pub trait Gate {
        fn pass(&self, row: &str);
    }

    pub struct Checking;

    impl Gate for Checking {
        fn pass(&self, row: &str) {
            checked(row).ok();
        }
    }

    pub fn behind_trait(gate: &dyn Gate, row: &str) {
        gate.pass(row);
        act();
    }
}

pub trait Sends {
    fn send(&self, word: &str);
}

pub struct Mail;

impl Sends for Mail {
    fn send(&self, _: &str) {}
}

/// Calls of `Mail::send`, by itself, by its trait and handed on.
pub mod sends {
    use super::*;

    pub fn itself(mail: &Mail) {
        mail.send("fixed");
    }

    pub fn by_trait(any: &dyn Sends) {
        any.send("fixed");
    }

    pub fn handed(mail: &Mail) -> fn(&Mail, &str) {
        mail.send(&other_path());
        Mail::send
    }
}

pub enum Kind {
    One,
    Two,
    Three,
}

pub fn names_one(kind: &Kind) -> u32 {
    match kind {
        Kind::One => 1,
        _ => 0,
    }
}

pub fn names_all(kind: &Kind) -> u32 {
    match kind {
        Kind::One => 1,
        Kind::Two | Kind::Three => 0,
    }
}

pub fn land(store: &Store) -> Result<u32, String> {
    let first = store.write("a")?;
    let second = store.tip()?;
    Ok(first + second)
}

pub fn each(store: &Store, paths: &[String]) -> Result<u32, String> {
    let mut sum = 0;
    for path in paths {
        sum += store.write(path)?;
    }
    store.tip()?;
    Ok(sum)
}

pub struct Record {
    pub id: u32,
    pub word: String,
}

pub struct Question {
    pub what: String,
    pub why: String,
}

/// Each makes a `Record`.
pub mod records {
    use super::*;

    pub fn from_what(question: &Question) -> Record {
        Record {
            id: 1,
            word: question.what.clone(),
        }
    }

    pub fn from_either(question: &Question, first: bool) -> Record {
        let word = if first { &question.what } else { &question.why };
        Record {
            id: 2,
            word: word.clone(),
        }
    }

    pub fn from_neither() -> Record {
        Record {
            id: 3,
            word: "none".to_owned(),
        }
    }
}

/// Values that go through many functions, through one that calls itself, and out of an object that holds more.
pub mod ways {
    use super::*;

    fn sixth(store: &Store, path: &str) {
        store.write(path).ok();
    }

    fn fifth(store: &Store, path: &str) {
        sixth(store, path);
    }

    fn fourth(store: &Store, path: &str) {
        fifth(store, path);
    }

    fn third(store: &Store, path: &str) {
        fourth(store, path);
    }

    fn second(store: &Store, path: &str) {
        third(store, path);
    }

    pub fn first(store: &Store, home: &Home) {
        second(store, &home.path());
        again(store, &home.path(), 3);
    }

    fn again(store: &Store, path: &str, times: u32) {
        if times > 0 {
            again(store, path, times - 1);
        }
        store.write(path).ok();
    }

    pub struct Holder {
        path: String,
        left: String,
    }

    impl Holder {
        fn left(&self) -> String {
            self.left.clone()
        }
    }

    pub fn from_left(store: &Store, home: &Home) -> String {
        let holder = Holder {
            path: home.path(),
            left: "/tmp".to_owned(),
        };
        store.write(&holder.left()).ok();
        holder.path
    }
}

#[derive(Clone)]
pub enum Event {
    Sent { to: String, by: String },
    Lost,
}

/// Each makes an `Event::Sent`.
pub mod events {
    use super::*;

    pub fn to_home(home: &Home) -> Event {
        Event::Sent {
            to: home.path(),
            by: "me".to_owned(),
        }
    }

    pub fn by_home(home: &Home) -> Event {
        Event::Sent {
            to: "me".to_owned(),
            by: home.path(),
        }
    }
}

/// A function that answers one of the things it is given, and a write through a borrow.
pub mod mixed {
    use super::*;

    fn chosen(first: bool, one: String, other: String) -> String {
        if first { one } else { other }
    }

    pub fn from_same(store: &Store, home: &Home, first: bool) {
        store.write(&chosen(first, home.path(), home.path())).ok();
    }

    pub fn from_chosen(store: &Store, home: &Home, first: bool) {
        store
            .write(&chosen(first, home.path(), "/tmp".to_owned()))
            .ok();
    }

    pub fn from_borrowed(store: &Store, home: &Home) {
        let mut path = "/tmp".to_owned();
        let lent = &mut path;
        *lent = home.path();
        store.write(&path).ok();
    }
}

/// A box stands for what it holds, a box among them, so its function seems to call itself ever deeper.
pub mod boxes {
    use super::*;

    pub trait Writes {
        fn word(&self) -> String;
        fn write_to(&self, store: &Store);
    }

    impl<T: Writes> Writes for Box<T> {
        fn word(&self) -> String {
            (**self).word()
        }

        fn write_to(&self, store: &Store) {
            store.write(&self.word()).ok();
            (**self).write_to(store);
        }
    }
}

/// Closures that are handed the path and give it on, or something of their own.
pub mod closures {
    use super::*;

    pub fn from_trimmed(store: &Store, home: &Home) {
        let path = Some(home.path()).map(|path| path.trim().to_owned());
        store.write(&path.unwrap_or_default()).ok();
    }

    pub fn from_replaced(store: &Store, home: &Home) {
        let path = Some(home.path()).map(|path| {
            if path.is_empty() {
                "/tmp".to_owned()
            } else {
                path
            }
        });
        store.write(&path.unwrap_or_default()).ok();
    }

    pub fn from_made(store: &Store, home: &Home, make: fn() -> String) {
        let path =
            Some(home.path()).map(|path| if path.is_empty() { make() } else { path });
        store.write(&path.unwrap_or_default()).ok();
    }

    pub fn from_inside(store: &Store, home: &Home) {
        store.write(&or_fixed(home.path())).ok();
    }

    fn or_fixed(path: String) -> String {
        let path = Some(path).map(|path| {
            if path.is_empty() {
                "/tmp".to_owned()
            } else {
                path
            }
        });
        path.unwrap_or_default()
    }
}

#[cfg(windows)]
pub mod elsewhere;

pub fn on_this_system() -> u32 {
    #[cfg(windows)]
    return 1;
    #[cfg(not(windows))]
    0
}

#[cfg(test)]
mod tests {
    #[test]
    fn it_works() {}
}

/// Each stands in a function named for what its array holds as an element of it is written.
pub mod elements {
    use super::*;

    pub fn all_fixed(store: &Store, home: &Home, at: usize) {
        let mut paths = ["/tmp".to_owned(), "/tmp".to_owned()];
        paths[at] = home.path();
        store.write(&paths[0]).ok();
    }

    pub fn all_right(store: &Store, home: &Home, at: usize) {
        let mut paths = [home.path(), home.path()];
        paths[at] = home.path();
        store.write(&paths[0]).ok();
    }

    pub fn one_made_wrong(store: &Store, home: &Home) {
        let mut paths = [home.path(), home.path()];
        paths[1] = other_path();
        store.write(&paths[0]).ok();
    }
}
