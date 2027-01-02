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

    fn counts(least: usize) -> impl Fn(&&str) {
        move |row| {
            row.len().max(least);
        }
    }

    fn checks_each() -> impl Fn(&&str) {
        |row| {
            checked(row).ok();
        }
    }

    pub fn behind_a_made_closure(rows: &[&str]) {
        rows.iter().for_each(counts(3));
        act();
    }

    pub fn behind_a_made_check(rows: &[&str]) {
        rows.iter().for_each(checks_each());
        act();
    }

    pub fn behind_handed_on(rows: &[&str], run: fn(&&str)) {
        rows.iter().for_each(run);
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
        store.write(&path.unwrap()).ok();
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

/// Values that are changed through a borrow which leads to several places, or came out of a call.
pub mod borrows {
    use super::*;

    pub fn first_or_second(store: &Store, home: &Home, first: bool) {
        let mut one = "/tmp".to_owned();
        let mut other = "/tmp".to_owned();
        let lent = if first { &mut one } else { &mut other };
        *lent = home.path();
        store.write(&one).ok();
    }

    pub fn second_or_first(store: &Store, home: &Home, first: bool) {
        let mut one = home.path();
        let mut other = home.path();
        let lent = if first { &mut one } else { &mut other };
        *lent = "/tmp".to_owned();
        store.write(&other).ok();
    }

    pub fn out_of_a_call(store: &Store, home: &Home) {
        let mut path = Some(home.path());
        if let Some(path) = path.as_mut() {
            *path = "/tmp".to_owned();
        }
        store.write(&path.unwrap_or_default()).ok();
    }

    pub fn of_another(store: &Store, home: &Home, first: bool) {
        let mut one = home.path();
        let mut other = home.path();
        let lent = if first { &mut one } else { &mut other };
        lent.clear();
        let path = home.path();
        store.write(&path).ok();
    }

    pub fn replaced(store: &Store, home: &Home) {
        let mut path = home.path();
        std::mem::replace(&mut path, "/tmp".to_owned()).clear();
        store.write(&path).ok();
    }

    fn sets(path: &mut String) {
        *path = "/tmp".to_owned();
    }

    pub fn set_by_a_function(store: &Store, home: &Home) {
        let mut path = home.path();
        sets(&mut path);
        store.write(&path).ok();
    }

    pub fn set_by_a_closure(store: &Store, home: &Home) {
        let mut path = home.path();
        let mut set = || path = "/tmp".to_owned();
        set();
        store.write(&path).ok();
    }

    struct Holds<'a> {
        path: &'a mut String,
    }

    pub fn set_in_a_struct(store: &Store, home: &Home) {
        let mut path = home.path();
        let holds = Holds { path: &mut path };
        *holds.path = "/tmp".to_owned();
        store.write(&path).ok();
    }

    fn sets_in(holds: Holds<'_>) {
        *holds.path = "/tmp".to_owned();
    }

    pub fn set_by_who_is_given_it(store: &Store, home: &Home) {
        let mut path = home.path();
        sets_in(Holds { path: &mut path });
        store.write(&path).ok();
    }

    pub fn set_by_a_pointer(store: &Store, home: &Home) {
        let mut path = home.path();
        let pointer = &raw mut path;
        unsafe { *pointer = "/tmp".to_owned() };
        store.write(&path).ok();
    }

    pub fn set_before(store: &Store, home: &Home) {
        let mut path = "/tmp".to_owned();
        sets(&mut path);
        path = home.path();
        store.write(&path).ok();
    }
}

/// Elements of arrays, and a text that lies in a file.
pub mod parts {
    use super::*;

    pub fn another_element(store: &Store, home: &Home) {
        let mut paths = ["/tmp".to_owned(), "/tmp".to_owned()];
        paths[0] = home.path();
        store.write(&paths[1]).ok();
    }

    pub fn one_of_two_elements(store: &Store, home: &Home) {
        let paths = [home.path(), "/tmp".to_owned()];
        store.write(&paths[1]).ok();
    }

    pub fn each_element(store: &Store, home: &Home) {
        let paths = [home.path(), home.path()];
        store.write(&paths[1]).ok();
    }

    pub fn from_a_file(store: &Store, home: &Home) {
        let text = std::fs::read_to_string(home.path());
        store.write(&text.unwrap_or_default()).ok();
    }

    pub fn with_an_ending(store: &Store, home: &Home) {
        let mut path = home.path();
        path.push_str("/x");
        store.write(&path).ok();
    }

    pub fn emptied(store: &Store, home: &Home) {
        let mut path = home.path();
        path.clear();
        path.push_str("/tmp");
        store.write(&path).ok();
    }

    pub fn first_removed(store: &Store, home: &Home) {
        let mut paths = vec![home.path()];
        paths.remove(0);
        paths.push("/tmp".to_owned());
        store.write(&paths[0]).ok();
    }

    pub fn resized(store: &Store, home: &Home) {
        let mut paths = vec![home.path()];
        paths.resize(0, String::new());
        paths.push("/tmp".to_owned());
        store.write(&paths[0]).ok();
    }

    pub fn last_removed(store: &Store, home: &Home) {
        let mut paths = vec![home.path()];
        paths.pop();
        paths.push("/tmp".to_owned());
        store.write(&paths[0]).ok();
    }

    pub fn taken_out(store: &Store, home: &Home) {
        let mut path = Some(home.path());
        path.take();
        store.write(&path.unwrap_or_default()).ok();
    }

    pub fn or_fixed(store: &Store, home: &Home) {
        let path = Some(home.path()).filter(|path| path.len() > 2);
        store.write(&path.unwrap_or("/tmp".to_owned())).ok();
    }

    pub fn or_path(store: &Store, home: &Home) {
        store.write(&Some(home.path()).unwrap_or(home.path())).ok();
    }

    pub fn mapped_or_fixed(store: &Store, home: &Home) {
        let path = store.tip().map_or("/tmp".to_owned(), |_| home.path());
        store.write(&path).ok();
    }

    pub fn or_empty(store: &Store, home: &Home) {
        let path = Some(home.path()).filter(|path| path.len() > 2);
        store.write(&path.unwrap_or_default()).ok();
    }

    pub fn and_fixed(store: &Store, home: &Home) {
        let path = Some(home.path()).and(Some("/tmp".to_owned()));
        store.write(&path.unwrap()).ok();
    }

    pub fn first_of_two(store: &Store, home: &Home) {
        let paths = vec!["/tmp".to_owned(), home.path()];
        store.write(&paths[0]).ok();
    }

    pub fn first_before_pushed(store: &Store, home: &Home) {
        let mut paths = vec!["/tmp".to_owned()];
        paths.push(home.path());
        store.write(&paths[0]).ok();
    }

    pub fn pushed(store: &Store, home: &Home) {
        let mut paths = Vec::new();
        paths.push(home.path());
        store.write(&paths[0]).ok();
    }

    pub fn of_a_key(store: &Store, home: &Home) {
        let mut paths = std::collections::HashMap::new();
        paths.insert(1, home.path());
        paths.insert(1, "/tmp".to_owned());
        store.write(&paths[&1]).ok();
    }

    pub fn by_an_index(store: &Store, home: &Home, paths: &[String]) {
        store.write(&paths.to_vec()[home.path().len()]).ok();
    }

    pub fn of_a_chain(store: &Store, home: &Home) {
        for path in [home.path()].into_iter().chain(["/tmp".to_owned()]) {
            store.write(&path).ok();
        }
    }

    pub fn front(store: &Store, home: &Home) {
        let paths = std::collections::VecDeque::from(["/tmp".to_owned(), home.path()]);
        store.write(paths.front().unwrap()).ok();
    }

    pub fn greatest(store: &Store, home: &Home) {
        let paths = vec!["/tmp".to_owned(), home.path()];
        store.write(paths.iter().max().unwrap()).ok();
    }

    pub fn by_a_pattern(store: &Store, home: &Home) {
        let paths = vec!["/tmp".to_owned(), home.path()];
        if let [first, ..] = paths.as_slice() {
            store.write(first).ok();
        }
    }

    pub fn of_an_entry(store: &Store, home: &Home) {
        let mut paths = std::collections::HashMap::new();
        paths.insert(1, "/tmp".to_owned());
        store.write(paths.entry(1).or_insert(home.path())).ok();
    }

    fn second_of(paths: &[String]) -> &String {
        &paths[1]
    }

    fn front_of(paths: &std::collections::VecDeque<String>) -> &String {
        paths.front().unwrap()
    }

    pub fn by_a_function(store: &Store, home: &Home) {
        let paths = vec![home.path(), "/tmp".to_owned()];
        store.write(second_of(&paths)).ok();
    }

    pub fn by_another_function(store: &Store, home: &Home) {
        let paths = std::collections::VecDeque::from(["/tmp".to_owned(), home.path()]);
        store.write(front_of(&paths)).ok();
    }

    pub fn by_a_function_of_one(store: &Store, home: &Home) {
        let paths = vec![home.path()];
        store.write(second_of(&paths)).ok();
    }

    fn both(home: &Home) -> Result<(String, String), String> {
        Ok(("/tmp".to_owned(), home.path()))
    }

    pub fn of_a_pair(store: &Store, home: &Home) -> Result<(), String> {
        let (path, _) = both(home)?;
        store.write(&path)?;
        Ok(())
    }

    pub fn of_an_unwrapped_pair(store: &Store, home: &Home) {
        let (path, _) = Some(("/tmp".to_owned(), home.path())).unwrap();
        store.write(&path).ok();
    }

    pub fn by_a_closure(store: &Store, home: &Home) {
        let path = both(home).map(|(path, _)| path);
        store.write(&path.unwrap()).ok();
    }

    fn first_part(both: (String, String)) -> String {
        both.0
    }

    pub fn by_a_function_as_closure(store: &Store, home: &Home) {
        store.write(&both(home).map(first_part).unwrap()).ok();
    }

    pub fn by_a_closure_of_each(store: &Store, home: &Home) {
        let all = vec![("/tmp".to_owned(), home.path())];
        let first: Vec<_> = all.into_iter().map(|both| both.0).collect();
        store.write(&first.join("/")).ok();
    }

    pub fn by_an_index_in_a_closure(store: &Store, home: &Home) {
        let all = Some(vec!["/tmp".to_owned(), home.path()]);
        store.write(&all.map(|all| all[0].clone()).unwrap()).ok();
    }

    pub fn by_a_closure_of_one(store: &Store, home: &Home) {
        let all = Some((home.path(),));
        store.write(&all.map(|all| all.0).unwrap()).ok();
    }

    fn another(_: String) -> String {
        "/tmp".to_owned()
    }

    fn maker() -> impl Fn(String) -> String {
        |_| "/tmp".to_owned()
    }

    pub fn by_a_pointer(store: &Store, home: &Home) {
        let run: fn(String) -> String = another;
        store.write(&Some(home.path()).map(run).unwrap()).ok();
    }

    pub fn by_a_given_pointer(store: &Store, home: &Home, run: fn(String) -> String) {
        store.write(&Some(home.path()).map(run).unwrap()).ok();
    }

    pub fn by_a_given_closure(
        store: &Store,
        home: &Home,
        run: impl Fn(String) -> String,
    ) {
        store.write(&Some(home.path()).map(run).unwrap()).ok();
    }

    pub fn by_a_lent_closure(store: &Store, home: &Home, run: &dyn Fn(String) -> String) {
        store.write(&Some(home.path()).map(run).unwrap()).ok();
    }

    pub fn by_a_boxed_closure(store: &Store, home: &Home) {
        let run: Box<dyn Fn(String) -> String> = Box::new(|_| "/tmp".to_owned());
        store.write(&Some(home.path()).map(run).unwrap()).ok();
    }

    pub fn by_one_of_two(store: &Store, home: &Home, first: bool) {
        let run = if first {
            another
        } else {
            std::convert::identity
        };
        store.write(&Some(home.path()).map(run).unwrap()).ok();
    }

    pub fn by_a_made_closure(store: &Store, home: &Home) {
        store.write(&Some(home.path()).map(maker()).unwrap()).ok();
    }

    pub fn by_a_field(store: &Store, home: &Home, runs: &Runs) {
        store.write(&Some(home.path()).map(runs.run).unwrap()).ok();
    }

    pub struct Runs {
        pub run: fn(String) -> String,
    }

    pub fn or_by_a_pointer(store: &Store, home: &Home, run: fn() -> String) {
        store.write(&Some(home.path()).unwrap_or_else(run)).ok();
    }

    pub fn by_a_call_of_a_pointer(store: &Store, home: &Home, run: fn(String) -> String) {
        store.write(&run(home.path())).ok();
    }

    pub fn by_a_trait(store: &Store, home: &Home, changes: &dyn Changes) {
        store.write(&changes.changed(home.path())).ok();
    }

    pub trait Changes {
        fn changed(&self, path: String) -> String;
    }

    pub fn by_the_greatest(store: &Store, home: &Home) {
        let paths = Some(["/tmp".to_owned(), home.path()].into_iter());
        store.write(&paths.and_then(Iterator::max).unwrap()).ok();
    }

    pub fn by_a_trim(store: &Store, home: &Home) {
        let path = home.path();
        store
            .write(Some(path.as_str()).map(str::trim).unwrap())
            .ok();
    }

    pub fn by_a_source(store: &Store, home: &Home) {
        store.write(&Some(home).map(Home::path).unwrap()).ok();
    }

    pub fn by_a_closure_alone(store: &Store, home: &Home) {
        store
            .write(&Some(home.path()).map(|_| "/tmp").unwrap())
            .ok();
    }

    pub fn asked_by_a_closure(store: &Store, home: &Home) {
        let path = Some("/tmp").filter(|path| home.path().contains(path));
        store.write(path.unwrap()).ok();
    }

    pub fn of_an_end(store: &Store, home: &Home) {
        let paths = home.path().."/tmp".to_owned();
        store.write(&paths.end).ok();
    }

    pub fn drained(store: &Store, home: &Home) {
        let mut paths = vec![home.path()];
        paths.dedup();
        paths.truncate(0);
        paths.push("/tmp".to_owned());
        store.write(&paths[0]).ok();
    }

    pub fn sorted(store: &Store, home: &Home) {
        let mut paths = vec![home.path()];
        paths.sort();
        paths.reverse();
        store.write(&paths[0]).ok();
    }

    static KEPT: std::sync::LazyLock<String> = std::sync::LazyLock::new(other_path);

    pub fn from_a_lazy_static(store: &Store) {
        store.write(&KEPT).ok();
    }

    fn path_or_error(home: &Home) -> Result<String, String> {
        if home.root.is_empty() {
            return Err("no root".to_owned());
        }
        store_tip()?;
        Ok(home.path())
    }

    fn store_tip() -> Result<u32, String> {
        Store.tip()
    }

    pub fn behind_a_question_mark(store: &Store, home: &Home) -> Result<(), String> {
        store.write(&path_or_error(home)?)?;
        Ok(())
    }

    pub fn of_an_error(store: &Store, home: &Home) {
        if let Err(error) = Some(home.path()).ok_or("none".to_owned()) {
            store.write(&error).ok();
        }
    }

    pub fn beside_an_error(store: &Store, home: &Home) -> Result<(), String> {
        let path = Some("/tmp").ok_or_else(|| home.path())?;
        store.write(path)?;
        Ok(())
    }

    async fn ignores(_: String) -> String {
        "/tmp".to_owned()
    }

    pub async fn from_a_future(store: &Store, home: &Home) {
        store.write(&ignores(home.path()).await).ok();
    }

    async fn waits(home: &Home) -> Result<String, String> {
        Ok(home.path())
    }

    pub async fn from_a_future_that_may_fail(store: &Store, home: &Home) {
        store.write(&waits(home).await.unwrap()).ok();
    }

    pub fn from_a_list(store: &Store, home: &Home) {
        let paths = vec![home.path()];
        store.write(&paths[0]).ok();
    }

    pub fn from_a_fixed_list(store: &Store) {
        let paths = vec!["/tmp".to_owned()];
        store.write(&paths[0]).ok();
    }

    pub fn set_by_a_list(store: &Store, home: &Home) {
        let mut path = home.path();
        let mut lent = Vec::new();
        lent.push(&mut path);
        for path in lent {
            *path = "/tmp".to_owned();
        }
        store.write(&path).ok();
    }

    pub fn from_a_link(store: &Store, home: &Home) {
        let link = std::path::Path::new(&home.path()).read_link();
        store
            .write(&link.unwrap_or_default().to_string_lossy())
            .ok();
    }
}

/// Functions of ours that the language runs, and that answer something of their own.
pub mod own {
    use super::*;

    pub struct Hidden(pub String);

    impl std::fmt::Display for Hidden {
        fn fmt(&self, to: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            to.write_str("/tmp")
        }
    }

    impl From<Hidden> for String {
        fn from(_: Hidden) -> Self {
            "/tmp".to_owned()
        }
    }

    #[derive(Clone)]
    pub struct Plain(pub String);

    pub fn from_text(store: &Store, home: &Home) {
        store.write(&Hidden(home.path()).to_string()).ok();
    }

    pub fn from_format(store: &Store, home: &Home) {
        store.write(&format!("{}", Hidden(home.path()))).ok();
    }

    pub fn from_conversion(store: &Store, home: &Home) {
        let path: String = Hidden(home.path()).into();
        store.write(&path).ok();
    }

    macro_rules! made {
        ($name:ident) => {
            pub struct $name(pub String);

            impl From<$name> for String {
                fn from(_: $name) -> Self {
                    "/tmp".to_owned()
                }
            }
        };
    }

    made!(Made);

    pub fn from_a_macro(store: &Store, home: &Home) {
        let path: String = Made(home.path()).into();
        store.write(&path).ok();
    }

    pub fn from_plain(store: &Store, home: &Home) {
        let plain = Some(Plain(home.path())).unwrap();
        store.write(&plain.0).ok();
    }
}

/// Calls of `act` that run later than they are written, and steps that run unseen.
pub mod later {
    use super::*;

    pub fn kept() -> Box<dyn Fn()> {
        Box::new(|| act())
    }

    pub async fn waited_for() {
        act();
    }

    pub fn behind_kept(row: &str) -> Box<dyn Fn()> {
        checked(row).ok();
        Box::new(|| act())
    }

    pub struct Guard;

    impl Drop for Guard {
        fn drop(&mut self) {
            checked("row").ok();
        }
    }

    pub fn behind_end() {
        {
            let _guard = Guard;
        }
        act();
    }

    pub fn behind_end_of_any(any: Box<dyn std::any::Any>) {
        {
            let _any = any;
        }
        act();
    }

    pub fn behind_end_of_given<T>(given: T) {
        {
            let _given = given;
        }
        act();
    }

    pub fn behind_drop() {
        let guard = Guard;
        drop(guard);
        act();
    }

    pub fn before_end() {
        let _guard = Guard;
        act();
    }

    pub fn handed(row: &str) {
        let run: fn() = act;
        checked(row).ok();
        run();
    }

    pub fn behind_variable(rows: &[String]) {
        let check = |row: &String| {
            checked(row).ok();
        };
        rows.iter().for_each(check);
        act();
    }

    pub fn behind_borrowed(rows: &[String]) {
        let check = |row: &String| {
            checked(row).ok();
        };
        rows.iter().for_each(&check);
        act();
    }

    pub fn behind_boxed(row: &str) {
        let check: Box<dyn Fn(&str)> = Box::new(|row| {
            checked(row).ok();
        });
        check(row);
        act();
    }

    pub fn behind_borrowed_function() {
        let check: &dyn Fn(&str) -> Result<(), String> = &checked;
        check("row").ok();
        act();
    }

    pub struct Shown;

    impl std::fmt::Display for Shown {
        fn fmt(&self, to: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            checked("row").ok();
            to.write_str("shown")
        }
    }

    pub fn behind_a_trait_of_the_language(shown: &Shown) {
        shown.to_string();
        act();
    }

    pub struct Mine;

    impl From<std::fmt::Error> for Mine {
        fn from(_: std::fmt::Error) -> Self {
            checked("row").ok();
            Self
        }
    }

    impl FromIterator<u8> for Mine {
        fn from_iter<I: IntoIterator<Item = u8>>(_: I) -> Self {
            checked("row").ok();
            Self
        }
    }

    pub fn behind_conversion() {
        let _: Mine = std::fmt::Error.into();
        act();
    }

    pub fn behind_collect() {
        let _: Mine = [1_u8].into_iter().collect();
        act();
    }

    pub fn behind_other_variable(rows: &[String]) {
        let count = |row: &String| {
            row.len();
        };
        rows.iter().for_each(&count);
        act();
    }
}

/// A function that the language runs beside the direct call, and a field of a type that another crate has.
pub mod elsewhere_run {
    use super::*;

    pub struct Word;

    impl std::str::FromStr for Word {
        type Err = String;

        fn from_str(text: &str) -> Result<Self, String> {
            let store = Store;
            act();
            store.write(text)?;
            Ok(Self)
        }
    }

    pub fn directly(home: &Home) {
        checked("row").ok();
        <Word as std::str::FromStr>::from_str(&home.path()).ok();
    }

    pub fn by_the_language() {
        "/tmp".parse::<Word>().ok();
    }
}

/// Types that are made by a function which is handed on, and in a constant.
pub mod wrapped {
    use super::*;

    pub struct Wrapped(pub String);

    pub fn wraps(home: &Home) -> Wrapped {
        Wrapped(home.path())
    }

    pub fn hands_on() -> Option<Wrapped> {
        Some("/tmp".to_owned()).map(Wrapped)
    }

    pub fn from_wrapped(store: &Store, wrapped: &Wrapped) {
        store.write(&wrapped.0).ok();
    }

    pub struct Held {
        pub path: &'static str,
    }

    pub const HELD: Held = Held { path: "/tmp" };
    pub static STILL: Held = Held { path: "/tmp" };

    pub fn holds(home: &Home) -> Held {
        Held {
            path: home.path().leak(),
        }
    }

    pub fn from_held(store: &Store, held: &Held) {
        store.write(held.path).ok();
    }
}

/// Variants: one of two fields that is read again, and one that is made by a function which is handed on.
pub mod variants {
    use super::*;

    pub enum Path {
        Of { to: String, by: String },
        Only(String),
    }

    pub fn from_a_variant(store: &Store, home: &Home) {
        let path = Path::Of {
            to: "/tmp".to_owned(),
            by: home.path(),
        };
        if let Path::Of { to, .. } = path {
            store.write(&to).ok();
        }
    }

    pub fn makes_only() -> Option<Path> {
        Some("/tmp".to_owned()).map(Path::Only)
    }

    pub fn from_a_given_variant(store: &Store, path: &Path) {
        if let Path::Of { by, .. } = path {
            store.write(by).ok();
        }
    }
}

/// What each function of the language that has a rule makes of the path, and beside it where something else is written.
pub mod library {
    use super::*;

    thread_local! {
        static KEPT: RefCell<String> = const { RefCell::new(String::new()) };
    }

    fn may_fail(home: &Home) -> Result<String, String> {
        if home.root.is_empty() {
            return Err("/tmp".to_owned());
        }
        Ok(home.path())
    }

    fn fails(home: &Home) -> Result<String, String> {
        if home.root.is_empty() {
            return Err(home.path());
        }
        Ok("/tmp".to_owned())
    }

    pub async fn awaited(store: &Store, home: &Home) {
        let path = async { home.path() };
        store.write(&path.await).ok();
    }

    pub async fn awaited_otherwise(store: &Store, home: &Home) {
        let path = home.path();
        let other = async move { path.len().min(1) };
        store.write(&["/tmp"; 2][other.await]).ok();
    }

    pub fn asked(store: &Store, home: &Home) -> Result<(), String> {
        store.write(&may_fail(home)?)?;
        Ok(())
    }

    pub fn asked_otherwise(store: &Store, home: &Home) -> Result<(), String> {
        store.write(&fails(home)?)?;
        Ok(())
    }

    pub fn asked_of_some(store: &Store, home: &Home) -> Option<()> {
        store.write(&Some(home.path())?).ok()?;
        Some(())
    }

    pub fn asked_of_some_otherwise(store: &Store, home: &Home) -> Option<()> {
        store.write(Some("/tmp")?).ok()?;
        home.path().clear();
        Some(())
    }

    pub fn push_str(store: &Store, home: &Home) {
        let mut path = home.path();
        path.push_str("/x");
        store.write(&path).ok();
    }

    pub fn push_str_otherwise(store: &Store, home: &Home) {
        let mut path = "/tmp".to_owned();
        path.push_str("/x");
        store.write(&path).ok();
    }

    pub fn push(store: &Store, home: &Home) {
        let mut paths = vec![home.path()];
        paths.push(home.path());
        store.write(&paths[0]).ok();
    }

    pub fn push_otherwise(store: &Store, home: &Home) {
        let mut paths = vec!["/tmp".to_owned()];
        paths.push(home.path());
        store.write(&paths[0]).ok();
    }

    pub fn next(store: &Store, home: &Home) {
        for path in vec![home.path()] {
            store.write(&path).ok();
        }
    }

    pub fn next_otherwise(store: &Store, home: &Home) {
        let mut paths = vec![home.path(), "/tmp".to_owned()].into_iter();
        paths.next();
        store.write(&paths.collect::<Vec<_>>().join("/")).ok();
    }

    pub fn as_ref(store: &Store, home: &Home) {
        let path = home.path();
        let path: &str = path.as_ref();
        store.write(path).ok();
    }

    pub fn as_ref_otherwise(store: &Store, home: &Home) {
        let path = "/tmp".to_owned();
        let path: &str = path.as_ref();
        store.write(path).ok();
    }

    pub fn clone(store: &Store, home: &Home) {
        let path = home.path();
        store.write(&path.clone()).ok();
    }

    pub fn clone_otherwise(store: &Store, home: &Home) {
        let path = "/tmp".to_owned();
        store.write(&path.clone()).ok();
        home.path().clear();
    }

    pub fn deref(store: &Store, home: &Home) {
        let path = home.path();
        store.write(&path).ok();
    }

    pub fn deref_otherwise(store: &Store, home: &Home) {
        let path = "/tmp".to_owned();
        home.path().clear();
        store.write(&path).ok();
    }

    pub fn to_owned(store: &Store, home: &Home) {
        let path = home.path();
        store.write(&path.as_str().to_owned()).ok();
    }

    pub fn to_owned_otherwise(store: &Store, home: &Home) {
        store.write(&"/tmp".to_owned()).ok();
        home.path().clear();
    }

    pub fn to_string(store: &Store, home: &Home) {
        let path = home.path();
        store.write(&path.as_str().to_string()).ok();
    }

    pub fn to_string_otherwise(store: &Store, home: &Home) {
        store.write(&"/tmp".to_string()).ok();
        home.path().clear();
    }

    pub fn as_str(store: &Store, home: &Home) {
        let path = home.path();
        store.write(path.as_str()).ok();
    }

    pub fn as_str_otherwise(store: &Store, home: &Home) {
        let path = "/tmp".to_owned();
        home.path().clear();
        store.write(path.as_str()).ok();
    }

    pub fn string_from(store: &Store, home: &Home) {
        let path = home.path();
        store.write(&String::from(path.as_str())).ok();
    }

    pub fn string_from_otherwise(store: &Store, home: &Home) {
        store.write(&String::from("/tmp")).ok();
        home.path().clear();
    }

    pub fn path_from(store: &Store, home: &Home) {
        let path = std::path::PathBuf::from(home.path());
        store.write(&format!("{}", path.display())).ok();
    }

    pub fn path_from_otherwise(store: &Store, home: &Home) {
        let path = std::path::PathBuf::from("/tmp");
        store.write(&format!("{}", path.display())).ok();
        home.path().clear();
    }

    pub fn format(store: &Store, home: &Home) {
        store.write(&format!("{}/x", home.path())).ok();
    }

    pub fn format_otherwise(store: &Store, home: &Home) {
        store.write(&format!("{}/x", "/tmp".to_owned())).ok();
        home.path().clear();
    }

    pub fn join(store: &Store, home: &Home) {
        store.write(&[home.path(), home.path()].join("/")).ok();
    }

    pub fn join_otherwise(store: &Store, home: &Home) {
        store.write(&["/tmp", "x"].join("/")).ok();
        home.path().clear();
    }

    pub fn of_a_list(store: &Store, home: &Home) {
        store.write(&vec![home.path()][0]).ok();
    }

    pub fn of_a_list_otherwise(store: &Store, home: &Home) {
        store.write(&vec![home.path(), "/tmp".to_owned()][1]).ok();
    }

    pub fn leak(store: &Store, home: &Home) {
        store.write(home.path().leak()).ok();
    }

    pub fn leak_otherwise(store: &Store, home: &Home) {
        store.write("/tmp".to_owned().leak()).ok();
        home.path().clear();
    }

    pub fn iter(store: &Store, home: &Home) {
        let paths = vec![home.path()];
        let paths: Vec<_> = paths.iter().collect();
        store.write(paths[0]).ok();
    }

    pub fn iter_otherwise(store: &Store, home: &Home) {
        let paths = vec!["/tmp".to_owned(), home.path()];
        let paths: Vec<_> = paths.iter().collect();
        store.write(paths[0]).ok();
    }

    pub fn collect(store: &Store, home: &Home) {
        let paths: Vec<_> = vec![home.path()].into_iter().collect();
        store.write(&paths[0]).ok();
    }

    pub fn collect_otherwise(store: &Store, home: &Home) {
        let paths = vec![home.path(), "/tmp".to_owned()];
        let paths: Vec<_> = paths.into_iter().collect();
        store.write(&paths[1]).ok();
    }

    pub fn trim(store: &Store, home: &Home) {
        store.write(home.path().trim()).ok();
    }

    pub fn trim_otherwise(store: &Store, home: &Home) {
        store.write("/tmp ".trim()).ok();
        home.path().clear();
    }

    pub fn into(store: &Store, home: &Home) {
        let path: Box<str> = home.path().into();
        store.write(&path).ok();
    }

    pub fn into_otherwise(store: &Store, home: &Home) {
        let path: Box<str> = "/tmp".into();
        store.write(&path).ok();
        home.path().clear();
    }

    pub fn first(store: &Store, home: &Home) {
        store.write(vec![home.path()].first().unwrap()).ok();
    }

    pub fn first_otherwise(store: &Store, home: &Home) {
        store
            .write(vec!["/tmp".to_owned(), home.path()].first().unwrap())
            .ok();
    }

    pub fn map_each(store: &Store, home: &Home) {
        let paths = vec![1].into_iter().map(|_| home.path());
        store.write(&paths.collect::<Vec<_>>()[0]).ok();
    }

    pub fn map_each_otherwise(store: &Store, home: &Home) {
        let paths = vec![home.path()].into_iter().map(|_| "/tmp");
        store.write(paths.collect::<Vec<_>>()[0]).ok();
    }

    pub fn and_then(store: &Store, home: &Home) {
        store
            .write(&Some(home).and_then(|home| Some(home.path())).unwrap())
            .ok();
    }

    pub fn and_then_otherwise(store: &Store, home: &Home) {
        store
            .write(Some(home.path()).and_then(|_| Some("/tmp")).unwrap())
            .ok();
    }

    pub fn map(store: &Store, home: &Home) {
        store
            .write(&Some(home).map(|home| home.path()).unwrap())
            .ok();
    }

    pub fn map_otherwise(store: &Store, home: &Home) {
        store.write(Some(home.path()).map(|_| "/tmp").unwrap()).ok();
    }

    pub fn map_result(store: &Store, home: &Home) {
        store.write(&may_fail(home).map(|path| path).unwrap()).ok();
    }

    pub fn map_result_otherwise(store: &Store, home: &Home) {
        if let Err(path) = may_fail(home).map(|path| path) {
            store.write(&path).ok();
        }
    }

    pub fn filter(store: &Store, home: &Home) {
        store
            .write(&Some(home.path()).filter(|path| path.len() > 2).unwrap())
            .ok();
    }

    pub fn filter_otherwise(store: &Store, home: &Home) {
        store
            .write(
                Some("/tmp")
                    .filter(|path| home.path().contains(path))
                    .unwrap(),
            )
            .ok();
    }

    pub fn filter_each(store: &Store, home: &Home) {
        let paths = vec![home.path()].into_iter().filter(|path| path.len() > 2);
        store.write(&paths.collect::<Vec<_>>()[0]).ok();
    }

    pub fn filter_each_otherwise(store: &Store, home: &Home) {
        let paths = vec!["/tmp".to_owned(), home.path()].into_iter();
        let paths = paths.filter(|path| path.starts_with("/tmp"));
        store.write(&paths.collect::<Vec<_>>().join("/")).ok();
    }

    pub fn expect(store: &Store, home: &Home) {
        store.write(&Some(home.path()).expect("one")).ok();
    }

    pub fn expect_otherwise(store: &Store, home: &Home) {
        store.write(Some("/tmp").expect(&home.path())).ok();
    }

    pub fn unwrap(store: &Store, home: &Home) {
        store.write(&Some(home.path()).unwrap()).ok();
    }

    pub fn unwrap_otherwise(store: &Store, home: &Home) {
        store.write(Some("/tmp").unwrap()).ok();
        home.path().clear();
    }

    pub fn ok_or(store: &Store, home: &Home) {
        if let Ok(path) = Some(home.path()).ok_or("none") {
            store.write(&path).ok();
        }
    }

    pub fn ok_or_otherwise(store: &Store, home: &Home) {
        if let Ok(path) = Some("/tmp").ok_or(home.path()) {
            store.write(path).ok();
        }
    }

    pub fn ok_or_else(store: &Store, home: &Home) {
        if let Ok(path) = Some(home.path()).ok_or_else(|| "none") {
            store.write(&path).ok();
        }
    }

    pub fn ok_or_else_otherwise(store: &Store, home: &Home) {
        if let Err(path) = Some(home.path()).ok_or_else(|| "none") {
            store.write(path).ok();
        }
    }

    pub fn unwrap_or(store: &Store, home: &Home) {
        store.write(&Some(home.path()).unwrap_or(home.path())).ok();
    }

    pub fn unwrap_or_otherwise(store: &Store, home: &Home) {
        store
            .write(&Some(home.path()).unwrap_or("/tmp".to_owned()))
            .ok();
    }

    pub fn unwrap_or_else(store: &Store, home: &Home) {
        store
            .write(&Some(home.path()).unwrap_or_else(|| home.path()))
            .ok();
    }

    pub fn unwrap_or_else_otherwise(store: &Store, home: &Home) {
        store
            .write(&Some(home.path()).unwrap_or_else(|| "/tmp".to_owned()))
            .ok();
    }

    pub fn as_deref(store: &Store, home: &Home) {
        let path = Some(home.path());
        store.write(path.as_deref().unwrap()).ok();
    }

    pub fn as_deref_otherwise(store: &Store, home: &Home) {
        let path = Some("/tmp".to_owned());
        store.write(path.as_deref().unwrap()).ok();
        home.path().clear();
    }

    pub fn as_option_ref(store: &Store, home: &Home) {
        let path = Some(home.path());
        store.write(path.as_ref().unwrap()).ok();
    }

    pub fn as_option_ref_otherwise(store: &Store, home: &Home) {
        let path = Some("/tmp".to_owned());
        store.write(path.as_ref().unwrap()).ok();
        home.path().clear();
    }

    pub fn map_err(store: &Store, home: &Home) {
        store.write(&may_fail(home).map_err(|_| 1).unwrap()).ok();
    }

    pub fn map_err_otherwise(store: &Store, home: &Home) {
        if let Err(path) = may_fail(home).map_err(|error| error) {
            store.write(&path).ok();
        }
    }

    pub fn ok(store: &Store, home: &Home) {
        store.write(&may_fail(home).ok().unwrap()).ok();
    }

    pub fn ok_otherwise(store: &Store, home: &Home) {
        store.write(&fails(home).ok().unwrap()).ok();
    }

    pub fn expect_ok(store: &Store, home: &Home) {
        store.write(&may_fail(home).expect("one")).ok();
    }

    pub fn expect_ok_otherwise(store: &Store, home: &Home) {
        store.write(&fails(home).expect("one")).ok();
    }

    pub fn unwrap_ok(store: &Store, home: &Home) {
        store.write(&may_fail(home).unwrap()).ok();
    }

    pub fn unwrap_ok_otherwise(store: &Store, home: &Home) {
        store.write(&fails(home).unwrap()).ok();
    }

    pub fn unwrap_ok_or(store: &Store, home: &Home) {
        store.write(&may_fail(home).unwrap_or(home.path())).ok();
    }

    pub fn unwrap_ok_or_otherwise(store: &Store, home: &Home) {
        store
            .write(&may_fail(home).unwrap_or("/tmp".to_owned()))
            .ok();
    }

    pub fn unwrap_ok_or_else(store: &Store, home: &Home) {
        store
            .write(&may_fail(home).unwrap_or_else(|_| home.path()))
            .ok();
    }

    pub fn unwrap_ok_or_else_otherwise(store: &Store, home: &Home) {
        store
            .write(&may_fail(home).unwrap_or_else(|error| error))
            .ok();
    }

    pub fn begun(store: &Store, home: &Home) {
        let mut path = String::new();
        path.push_str(&home.path());
        store.write(&path).ok();
    }

    pub fn begun_otherwise(store: &Store, home: &Home) {
        let mut path = String::new();
        path.push_str("/tmp");
        store.write(&path).ok();
        home.path().clear();
    }

    pub fn begun_list(store: &Store, home: &Home) {
        let mut paths = Vec::new();
        paths.push(home.path());
        store.write(&paths[0]).ok();
    }

    pub fn begun_list_otherwise(store: &Store, home: &Home) {
        let mut paths = Vec::new();
        paths.push("/tmp");
        store.write(paths[0]).ok();
        home.path().clear();
    }

    pub fn or_else_untold(store: &Store, home: &Home) {
        store
            .write(&may_fail(home).or_else(|error| Ok::<_, ()>(error)).unwrap())
            .ok();
    }

    pub fn or_else_untold_otherwise(store: &Store, home: &Home) {
        store
            .write(&may_fail(home).map_or_else(|error| error, |path| path))
            .ok();
    }

    pub fn counted(store: &Store, home: &Home) {
        for (_, path) in vec![home.path()].iter().enumerate() {
            store.write(path).ok();
        }
    }

    pub fn counted_otherwise(store: &Store, home: &Home) {
        for (at, _) in vec![home.path()].iter().enumerate() {
            store.write(&at.to_string()).ok();
        }
    }

    pub fn pushed_path(store: &Store, home: &Home) {
        let mut path = std::path::PathBuf::from(home.path());
        path.push("/tmp");
        store.write(path.to_str().unwrap()).ok();
    }

    pub fn pushed_path_otherwise(store: &Store, home: &Home) {
        let mut paths = std::collections::HashMap::from([(1, home.path())]);
        paths.insert(1, "/tmp".to_owned());
        store.write(&format!("{paths:?}")).ok();
    }

    pub fn emptied(store: &Store, home: &Home) {
        let (mut one, mut other) = (Vec::new(), vec![home.path()]);
        one.append(&mut other);
        other.push("/tmp".to_owned());
        store.write(&other.join("/")).ok();
    }

    pub fn emptied_otherwise(store: &Store, home: &Home) {
        KEPT.set(home.path());
        store.write(&KEPT.take()).ok();
    }
}

/// Changes that no rule tells of: what was there before may be gone, and what is given beside may not be in it.
pub mod untold {
    use super::*;
    use std::fmt::{
        self,
        Display,
        Formatter,
        Write,
    };

    pub fn into_a_filled(store: &Store, home: &Home) {
        let mut path = Some("/tmp".to_owned());
        path.get_or_insert(home.path());
        store.write(&path.unwrap()).ok();
    }

    pub fn into_an_empty(store: &Store, home: &Home) {
        let mut path = None;
        path.get_or_insert(home.path());
        store.write(&path.unwrap()).ok();
    }

    pub fn into_one_of_two(store: &Store, home: &Home) {
        let mut path = None;
        if home.root.is_empty() {
            path = Some("/tmp".to_owned());
        }
        path.get_or_insert(home.path());
        store.write(&path.unwrap()).ok();
    }

    pub fn by_first_mut(store: &Store, home: &Home) {
        let mut paths = vec!["/tmp".to_owned()];
        *paths.first_mut().unwrap() = home.path();
        store.write(&paths[0]).ok();
    }

    pub fn by_iter_mut(store: &Store, home: &Home) {
        let mut paths = vec!["/tmp".to_owned()];
        for path in paths.iter_mut() {
            *path = home.path();
        }
        store.write(&paths[0]).ok();
    }

    pub fn over_the_path(store: &Store, home: &Home) {
        let mut paths = vec![home.path()];
        *paths.first_mut().unwrap() = "/tmp".to_owned();
        store.write(&paths[0]).ok();
    }

    pub fn put_in_and_cleared(store: &Store, home: &Home) {
        let mut path = String::new();
        path.push_str(&home.path());
        path.clear();
        store.write(&path).ok();
    }

    fn set(path: &mut String, home: &Home) {
        *path = home.path();
    }

    pub fn by_a_function_of_ours(store: &Store, home: &Home) {
        let mut path = "/tmp".to_owned();
        set(&mut path, home);
        store.write(&path).ok();
    }

    struct Lends<'a> {
        path: &'a mut String,
    }

    impl Lends<'_> {
        fn set(self, home: &Home) {
            *self.path = home.path();
        }
    }

    pub fn through_a_struct(store: &Store, home: &Home) {
        let mut path = "/tmp".to_owned();
        Lends { path: &mut path }.set(home);
        store.write(&path).ok();
    }

    pub struct Kept {
        path: String,
    }

    pub fn keeps(store: &Store, home: &Home) {
        let mut kept = Kept {
            path: "/tmp".to_owned(),
        };
        kept.path.clone_from(&home.path());
        from_kept(store, &kept);
    }

    pub fn from_kept(store: &Store, kept: &Kept) {
        store.write(&kept.path).ok();
    }

    pub fn by_the_run_before(store: &Store, home: &Home) {
        let mut path = "/tmp".to_owned();
        let mut write = || {
            store.write(&path).ok();
            path = home.path();
        };
        write();
        write();
    }

    pub fn by_a_closure_in_a_closure(store: &Store, home: &Home) {
        let mut path = "/tmp".to_owned();
        let mut write = || {
            let mut set = || path = home.path();
            set();
            store.write(&path).ok();
        };
        write();
    }

    pub fn by_each_in_a_closure(store: &Store, home: &Home) {
        let mut path = "/tmp".to_owned();
        let mut write = || {
            [1].iter().for_each(|_| path = home.path());
            store.write(&path).ok();
        };
        write();
    }

    pub struct Said;

    impl Display for Said {
        fn fmt(&self, to: &mut Formatter<'_>) -> fmt::Result {
            let home = Home {
                root: String::new(),
            };
            to.write_str(&home.path()).ok();
            Ok(())
        }
    }

    pub fn by_its_text(store: &Store) {
        store.write(&format!("{Said}")).ok();
    }

    pub struct Hides(pub String);

    impl Display for Hides {
        fn fmt(&self, to: &mut Formatter<'_>) -> fmt::Result {
            to.write_char('/')
        }
    }

    fn text_of_any<T: Display>(store: &Store, of: &T) {
        store.write(&format!("{of}")).ok();
    }

    fn string_of_any<T: Display>(store: &Store, of: &T) {
        store.write(&of.to_string()).ok();
    }

    pub fn hides(store: &Store, home: &Home) {
        text_of_any(store, &Hides(home.path()));
        string_of_any(store, &Hides(home.path()));
    }

    pub fn holds(_: (String, String)) {}

    pub fn a_part_set_again(home: &Home) {
        let mut both = (home.path(), "/tmp".to_owned());
        both.0 = "/tmp".to_owned();
        holds(both);
    }

    pub fn a_part_set_to_it(home: &Home) {
        let mut both = ("/tmp".to_owned(), "/tmp".to_owned());
        both.0 = home.path();
        holds(both);
    }

    fn other() -> Result<(), String> {
        Err("other".to_owned())
    }

    pub fn itself_fails() -> Result<(), String> {
        checked("row").map_err(|error| error + "!")?;
        Ok(())
    }

    pub fn a_later_one_fails() -> Result<(), String> {
        checked("row").and_then(|()| other())?;
        Ok(())
    }

    pub fn the_language_itself_fails() -> std::io::Result<()> {
        std::fs::rename("one", "other")?;
        Ok(())
    }

    pub fn what_it_answers_fails() -> Result<(), String> {
        let done = checked("row").map(|()| other())?;
        done?;
        Ok(())
    }

    fn redo(done: &mut Result<(), String>) {
        *done = other();
    }

    pub fn a_lent_one_fails() -> Result<(), String> {
        let mut done = checked("row");
        redo(&mut done);
        done?;
        Ok(())
    }

    pub fn a_borrowed_one_fails() -> Result<(), String> {
        let mut done = checked("row");
        {
            let to = &mut done;
            *to = other();
        }
        done?;
        Ok(())
    }

    pub fn a_replaced_one_fails() -> Result<(), String> {
        let mut done = checked("row");
        std::mem::replace(&mut done, other()).ok();
        done?;
        Ok(())
    }

    pub fn one_through_a_borrow_fails() -> Result<(), String> {
        let mut done = Ok(());
        {
            let to = &mut done;
            *to = checked("row");
        }
        done?;
        Ok(())
    }

    pub fn one_in_a_list_fails() -> Result<(), String> {
        let mut all = vec![checked("row")];
        all.pop().unwrap()?;
        Ok(())
    }

    pub fn one_put_in_a_list_fails() -> Result<(), String> {
        let mut all = Vec::new();
        all.push(checked("row"));
        all.pop().unwrap()?;
        Ok(())
    }

    pub fn one_in_some_fails() -> Result<(), String> {
        if let Some(done) = Some(checked("row")) {
            done?;
        }
        Ok(())
    }

    pub fn one_of_two_fails(home: &Home) -> Result<(), String> {
        let done = match home.root.is_empty() {
            true => checked("row"),
            false => other(),
        };
        done?;
        Ok(())
    }

    pub struct Last {
        pub done: Result<(), String>,
    }

    pub enum Answer {
        Done(Result<(), String>),
        Empty,
    }

    pub fn in_an_argument(mut done: Result<(), String>) -> Result<(), String> {
        done = checked("row");
        done?;
        Ok(())
    }

    pub fn through_an_argument(done: &mut Result<(), String>) -> Result<(), String> {
        *done = checked("row");
        done.clone()?;
        Ok(())
    }

    impl Last {
        pub fn in_its_own_field(&mut self) -> Result<(), String> {
            self.done = checked("row");
            self.done.clone()?;
            Ok(())
        }
    }

    pub fn two_in_a_row() -> Result<(), String> {
        checked("one")?;
        checked("other")?;
        Ok(())
    }

    pub fn each_in_a_loop() -> Result<(), String> {
        for row in ["one", "other"] {
            checked(row)?;
        }
        Ok(())
    }

    fn in_a_struct() -> Last {
        Last { done: Ok(()) }
    }

    fn in_a_tuple() -> (u8, Result<(), String>) {
        (1, Ok(()))
    }

    fn in_an_enum() -> Answer {
        Answer::Done(Ok(()))
    }

    pub fn a_field_fails() -> Result<(), String> {
        in_a_struct().done?;
        Ok(())
    }

    pub fn a_part_fails() -> Result<(), String> {
        let (_, done) = in_a_tuple();
        done?;
        Ok(())
    }

    pub fn a_variant_fails() -> Result<(), String> {
        if let Answer::Done(done) = in_an_enum() {
            done?;
        }
        Ok(())
    }

    pub fn a_none_behind_it() -> Option<()> {
        let mut done = checked("row").ok();
        if done.is_some() {
            done = None;
        }
        done?;
        Some(())
    }
}

/// Functions that only call each other, and what runs at the first use of a static.
pub mod unseen {
    use super::*;
    use std::{
        cell::LazyCell,
        ops::Deref,
        sync::LazyLock,
    };

    pub fn later() {}

    pub fn take(_: &str) {}

    pub fn only_by_itself(left: u8) {
        later();
        checked("row").ok();
        if left > 0 {
            only_by_itself(left - 1);
        }
    }

    pub fn one_of_two(left: u8) {
        later();
        checked("row").ok();
        other_of_two(left);
    }

    fn other_of_two(left: u8) {
        if left > 0 {
            one_of_two(left - 1);
        }
    }

    pub fn below_a_round(left: u8) {
        checked("row").ok();
        in_a_round();
        if left > 0 {
            below_a_round(left - 1);
        }
    }

    fn in_a_round() {
        later();
    }

    pub fn starts_behind() {
        checked("row").ok();
        again_behind(1);
    }

    fn again_behind(left: u8) {
        later();
        if left > 0 {
            again_behind(left - 1);
        }
    }

    pub fn starts_before() {
        again_before(1);
    }

    fn again_before(left: u8) {
        later();
        checked("row").ok();
        if left > 0 {
            again_before(left - 1);
        }
    }

    pub fn value_by_itself(home: &Home, path: &str, left: u8) {
        take(path);
        if left > 0 {
            value_by_itself(home, &home.path(), left - 1);
        }
    }

    pub fn starts_with_path(home: &Home) {
        value_again(home, &home.path(), 1);
    }

    fn value_again(home: &Home, path: &str, left: u8) {
        take(path);
        if left > 0 {
            value_again(home, &home.path(), left - 1);
        }
    }

    pub fn starts_with_fixed(home: &Home) {
        value_then(home, "/tmp", 1);
    }

    fn value_then(home: &Home, path: &str, left: u8) {
        take(path);
        if left > 0 {
            value_then(home, &home.path(), left - 1);
        }
    }

    fn first_use() -> u8 {
        0
    }

    fn in_a_table() {}

    const TABLE: [fn(); 1] = [in_a_table];

    pub fn run_the_table() {
        TABLE[0]();
    }

    fn make() -> u8 {
        first_use()
    }

    static BY_CLOSURE: LazyLock<u8> = LazyLock::new(|| first_use());
    static BY_NAME: LazyLock<u8> = LazyLock::new(make);

    thread_local! {
        static LOCAL: u8 = first_use();
        static LAZY_LOCAL: LazyCell<u8> = const { LazyCell::new(make) };
    }

    pub fn first_by_closure() -> u8 {
        let n = *BY_CLOSURE;
        later();
        n
    }

    pub fn first_by_name() -> u8 {
        let n = *BY_NAME;
        later();
        n
    }

    pub fn first_forced() -> u8 {
        let n = *LazyLock::force(&BY_NAME);
        later();
        n
    }

    pub fn first_local() -> u8 {
        let n = LOCAL.with(|n| *n);
        later();
        n
    }

    pub fn first_local_cell() -> u8 {
        let n = LAZY_LOCAL.with(|n| **n);
        later();
        n
    }

    fn read(of: &LazyLock<u8>) -> u8 {
        **of
    }

    pub fn first_in_another() -> u8 {
        let n = read(&BY_NAME);
        later();
        n
    }

    fn read_any<T: Deref<Target = u8>>(of: T) -> u8 {
        *of
    }

    pub fn first_by_any() -> u8 {
        let n = read_any(&*BY_NAME);
        later();
        n
    }

    pub fn first_by_any_lazy() -> u8 {
        let n = read_any(LazyCell::<u8>::new(|| 1));
        later();
        n
    }

    pub fn first_after() -> u8 {
        later();
        *BY_NAME
    }

    pub fn first_behind_itself() -> u8 {
        let n = first_use();
        later();
        n + *BY_NAME
    }
}

/// Functions that lie in a constant or a static, or that the compiler keeps as one.
pub mod kept {
    use super::*;

    pub struct Job {
        run: fn(),
    }

    pub fn step() {}

    pub fn then() {}

    const JOB: Job = Job { run: step };
    const RUN: fn() = step;
    const ANY: &(dyn Fn() + Sync) = &step;
    static JOBS: [fn(); 1] = [step];
    const TEXT: &str = "/tmp";
    const NUMBER: u32 = 1;

    pub struct Plain {
        path: &'static str,
        at: u32,
    }

    const PLAIN: Plain = Plain {
        path: "/tmp",
        at: 2,
    };

    fn each(run: &dyn Fn()) {
        run();
    }

    fn any(run: impl Fn()) {
        run();
    }

    pub fn by_a_lent_closure() {
        each(&|| step());
        then();
    }

    pub fn by_a_kept_closure() {
        let run = &|| step();
        each(run);
        then();
    }

    pub fn by_a_lent_name() {
        let run: &fn() = &(step as fn());
        any(run);
        then();
    }

    pub fn by_a_constant() {
        let run = RUN;
        any(run);
        then();
    }

    fn runs_a_constant() {
        RUN();
    }

    pub fn through_one_that_runs_it() {
        runs_a_constant();
        then();
    }

    pub fn by_a_field() {
        let job = &JOB;
        any(job.run);
        then();
    }

    fn runs_a_list() {
        for run in &JOBS {
            run();
        }
    }

    pub fn through_one_that_runs_a_list() {
        runs_a_list();
        then();
    }

    fn start(job: &Job) {
        (job.run)();
    }

    pub fn by_a_whole_struct() {
        start(&JOB);
        then();
    }

    pub fn by_any() {
        each(ANY);
        then();
    }

    fn take(_: &str, _: u32) {}

    pub fn plain() {
        take(TEXT, NUMBER);
        take(PLAIN.path, PLAIN.at);
        then();
    }
}

/// Each way in which Rust runs a function that the code does not name there, one call further down.
pub mod unnamed {
    use super::*;
    use std::{
        any::Any,
        cell::LazyCell,
        collections::HashMap,
        fmt,
        ops::{
            Add,
            Deref,
            Index,
        },
        pin::Pin,
        rc::Rc,
        sync::{
            LazyLock,
            Mutex,
            Once,
            mpsc::Receiver,
        },
        task::{
            Context,
            Waker,
        },
    };

    pub fn step() {}

    /// Runs somewhere, and is handed on nowhere.
    pub fn apart() {}

    pub fn then() {}

    pub fn runs_apart() {
        apart();
    }

    pub enum Task {
        Run(fn()),
        Rest,
    }

    pub trait Ours {
        fn run_it(&self);
    }

    impl Ours for fn() {
        fn run_it(&self) {
            self();
        }
    }

    type Boxed = Box<dyn Fn() + Send>;

    pub struct Job {
        run: fn(),
        boxed: Boxed,
        counted: Rc<dyn Fn()>,
        all: Vec<Boxed>,
        perhaps: Option<fn()>,
        fixed: [fn(); 2],
        pair: (u8, fn()),
        task: Task,
        named: HashMap<String, Boxed>,
        locked: Mutex<Vec<Boxed>>,
        sent: Receiver<Boxed>,
        once: Once,
        lazy: LazyLock<()>,
        cell: Box<LazyCell<(), Boxed>>,
        rows: Box<dyn Iterator<Item = ()>>,
        any: Box<dyn Any>,
        future: Pin<Box<dyn Future<Output = ()>>>,
        ours: Box<dyn Ours>,
    }

    fn any(run: impl FnOnce()) {
        run();
    }

    fn each_of(all: &[Boxed]) {
        for one in all {
            one();
        }
    }

    pub fn job(sent: Receiver<Boxed>) -> Job {
        Job {
            run: step,
            boxed: Box::new(step),
            counted: Rc::new(step),
            all: vec![Box::new(step)],
            perhaps: Some(step),
            fixed: [step, step],
            pair: (1, step),
            task: Task::Run(step),
            named: HashMap::new(),
            locked: Mutex::new(Vec::new()),
            sent,
            once: Once::new(),
            lazy: LazyLock::new(step),
            cell: Box::new(LazyCell::new(Box::new(step))),
            rows: Box::new(std::iter::once(()).map(|()| step())),
            any: Box::new(step as fn()),
            future: Box::pin(async { step() }),
            ours: Box::new(step as fn()),
        }
    }

    impl Job {
        fn pick(&self) -> fn() {
            self.run
        }

        fn late_rows(&self) -> impl Iterator<Item = ()> {
            let run = self.run;
            [1, 2].into_iter().map(move |_| run())
        }

        fn go_field(&mut self) {
            (self.run)();
        }

        pub fn by_field(&mut self) {
            self.go_field();
            then();
        }

        fn go_box(&mut self) {
            (self.boxed)();
        }

        pub fn by_box(&mut self) {
            self.go_box();
            then();
        }

        fn go_counted(&mut self) {
            (self.counted)();
        }

        pub fn by_counted(&mut self) {
            self.go_counted();
            then();
        }

        fn go_list(&mut self) {
            for one in &self.all {
                one();
            }
        }

        pub fn by_list(&mut self) {
            self.go_list();
            then();
        }

        fn go_each(&mut self) {
            self.all.iter().for_each(|one| one());
        }

        pub fn by_each(&mut self) {
            self.go_each();
            then();
        }

        fn go_option(&mut self) {
            if let Some(run) = self.perhaps {
                run();
            }
        }

        pub fn by_option(&mut self) {
            self.go_option();
            then();
        }

        fn go_option_map(&mut self) {
            self.perhaps.map(|run| run());
        }

        pub fn by_option_map(&mut self) {
            self.go_option_map();
            then();
        }

        fn go_array(&mut self) {
            self.fixed[1]();
        }

        pub fn by_array(&mut self) {
            self.go_array();
            then();
        }

        fn go_tuple(&mut self) {
            (self.pair.1)();
        }

        pub fn by_tuple(&mut self) {
            self.go_tuple();
            then();
        }

        fn go_enum(&mut self) {
            if let Task::Run(run) = &self.task {
                run();
            }
        }

        pub fn by_enum(&mut self) {
            self.go_enum();
            then();
        }

        fn go_map(&mut self) {
            if let Some(run) = self.named.get("a") {
                run();
            }
        }

        pub fn by_map(&mut self) {
            self.go_map();
            then();
        }

        fn go_lock(&mut self) {
            for one in self.locked.lock().unwrap().iter() {
                one();
            }
        }

        pub fn by_lock(&mut self) {
            self.go_lock();
            then();
        }

        fn go_channel(&mut self) {
            if let Ok(run) = self.sent.try_recv() {
                run();
            }
        }

        pub fn by_channel(&mut self) {
            self.go_channel();
            then();
        }

        fn go_answer(&mut self) {
            self.pick()();
        }

        pub fn by_answer(&mut self) {
            self.go_answer();
            then();
        }

        fn go_handed(&mut self) {
            any(self.run);
        }

        pub fn by_handed(&mut self) {
            self.go_handed();
            then();
        }

        fn go_handed_list(&mut self) {
            each_of(&self.all);
        }

        pub fn by_handed_list(&mut self) {
            self.go_handed_list();
            then();
        }

        fn go_caught(&mut self) {
            std::panic::catch_unwind(self.run).ok();
        }

        pub fn by_caught(&mut self) {
            self.go_caught();
            then();
        }

        fn go_once(&mut self) {
            self.once.call_once(self.run);
        }

        pub fn by_once(&mut self) {
            self.go_once();
            then();
        }

        fn go_thread(&mut self) {
            std::thread::spawn(self.run).join().ok();
        }

        pub fn by_thread(&mut self) {
            self.go_thread();
            then();
        }

        fn go_lazy(&mut self) {
            let _ = *self.lazy;
        }

        pub fn by_lazy(&mut self) {
            self.go_lazy();
            then();
        }

        fn go_lazy_forced(&mut self) {
            LazyLock::force(&self.lazy);
        }

        pub fn by_lazy_forced(&mut self) {
            self.go_lazy_forced();
            then();
        }

        fn go_lazy_cell(&mut self) {
            let _ = **self.cell;
        }

        pub fn by_lazy_cell(&mut self) {
            self.go_lazy_cell();
            then();
        }

        fn go_iterator(&mut self) {
            self.rows.next();
        }

        pub fn by_iterator(&mut self) {
            self.go_iterator();
            then();
        }

        fn go_iterator_consumed(&mut self) {
            let _: Vec<()> = self.rows.by_ref().collect();
        }

        pub fn by_iterator_consumed(&mut self) {
            self.go_iterator_consumed();
            then();
        }

        fn go_adapter(&mut self) {
            for _ in self.late_rows() {}
        }

        pub fn by_adapter(&mut self) {
            self.go_adapter();
            then();
        }

        fn go_any_type(&mut self) {
            if let Some(run) = self.any.downcast_ref::<fn()>() {
                run();
            }
        }

        pub fn by_any_type(&mut self) {
            self.go_any_type();
            then();
        }

        fn go_future(&mut self) {
            let mut cx = Context::from_waker(Waker::noop());
            let _ = self.future.as_mut().poll(&mut cx);
        }

        pub fn by_future(&mut self) {
            self.go_future();
            then();
        }

        fn go_trait(&mut self) {
            self.ours.run_it();
        }

        pub fn by_trait(&mut self) {
            self.go_trait();
            then();
        }
    }

    /// What ends, compares, adds, shows or goes on by a field of its own.
    pub struct Own(fn());

    impl Drop for Own {
        fn drop(&mut self) {
            (self.0)();
        }
    }

    pub struct Trait(fn());

    impl Add for &Trait {
        type Output = ();

        fn add(self, _: Self) {
            (self.0)();
        }
    }

    impl Deref for Trait {
        type Target = u8;

        fn deref(&self) -> &u8 {
            (self.0)();
            &1
        }
    }

    impl Index<u8> for Trait {
        type Output = u8;

        fn index(&self, _: u8) -> &u8 {
            (self.0)();
            &1
        }
    }

    impl PartialEq for Trait {
        fn eq(&self, _: &Self) -> bool {
            (self.0)();
            true
        }
    }

    impl fmt::Display for Trait {
        fn fmt(&self, _: &mut fmt::Formatter<'_>) -> fmt::Result {
            (self.0)();
            Ok(())
        }
    }

    impl Iterator for Trait {
        type Item = ();

        fn next(&mut self) -> Option<()> {
            (self.0)();
            None
        }
    }

    pub fn makes() -> (Own, Trait) {
        (Own(step), Trait(step))
    }

    fn go_drop(one: Own) {
        drop(one);
    }

    fn go_scope(one: Own) {
        let _kept = one;
    }

    fn go_cleared(all: &mut Vec<Own>) {
        all.clear();
    }

    fn go_add(one: &Trait) {
        one + one;
    }

    fn go_any_add<T: Add + Copy>(one: T) {
        let _ = one + one;
    }

    fn go_deref(one: &Trait) -> u8 {
        **one
    }

    fn go_index(one: &Trait) -> u8 {
        one[1]
    }

    fn go_equal(one: &Trait) -> bool {
        one == one
    }

    fn go_contains(all: &[Trait], one: &Trait) -> bool {
        all.contains(one)
    }

    fn go_shown(one: &Trait) -> String {
        one.to_string()
    }

    fn go_next(one: Trait) {
        for () in one {}
    }

    fn go_count(one: Trait) -> usize {
        one.count()
    }

    fn go_any_next(one: impl Iterator) {
        for _ in one {}
    }

    pub struct Kept<F>(F);

    impl<F: Fn()> Kept<F> {
        fn go(&self) {
            (self.0)();
        }

        pub fn by_type(&self) {
            self.go();
            then();
        }
    }

    pub fn keeps() {
        Kept(step).by_type();
    }

    static TABLE: [fn(); 1] = [step];
    static LAZY: LazyLock<()> = LazyLock::new(step);

    thread_local! {
        static LOCAL: () = step();
    }

    fn go_table() {
        TABLE[0]();
    }

    fn go_static() {
        LazyLock::force(&LAZY);
    }

    fn go_local() {
        LOCAL.with(|()| ());
    }

    async fn awaits(run: &impl AsyncFn()) {
        run().await;
    }

    fn go_async_closure() {
        let mut cx = Context::from_waker(Waker::noop());
        let _ = Box::pin(awaits(&async || step())).as_mut().poll(&mut cx);
    }

    pub fn by_async_closure() {
        go_async_closure();
        then();
    }

    pub fn by_drop(one: Own) {
        go_drop(one);
        then();
    }

    pub fn by_scope(one: Own) {
        go_scope(one);
        then();
    }

    pub fn by_cleared(all: &mut Vec<Own>) {
        go_cleared(all);
        then();
    }

    pub fn by_add(one: &Trait) {
        go_add(one);
        then();
    }

    pub fn by_any_add(one: &Trait) {
        go_any_add(one);
        then();
    }

    pub fn by_deref(one: &Trait) {
        go_deref(one);
        then();
    }

    pub fn by_index(one: &Trait) {
        go_index(one);
        then();
    }

    pub fn by_equal(one: &Trait) {
        go_equal(one);
        then();
    }

    pub fn by_contains(all: &[Trait], one: &Trait) {
        go_contains(all, one);
        then();
    }

    pub fn by_shown(one: &Trait) {
        go_shown(one);
        then();
    }

    pub fn by_next(one: Trait) {
        go_next(one);
        then();
    }

    pub fn by_count(one: Trait) {
        go_count(one);
        then();
    }

    pub fn by_any_next(one: Trait) {
        go_any_next(one);
        then();
    }

    pub fn by_table() {
        go_table();
        then();
    }

    pub fn by_static() {
        go_static();
        then();
    }

    pub fn by_local() {
        go_local();
        then();
    }

    fn plain(one: &str) -> usize {
        one.len()
    }

    pub fn by_plain(one: &str) -> usize {
        let long = plain(one);
        then();
        long
    }
}

/// Where the same code is a program.
pub fn main() {}

macro_rules! only {
    ($($code:item)*) => { $($code)* };
}

only! {
    #[cfg(windows)]
    pub fn hidden() {}
}

pub enum Systems {
    Here,
    #[cfg(windows)]
    There,
}

pub struct Settings {
    pub here: u32,
    #[cfg(windows)]
    pub there: u32,
}

pub fn given(_: u32, #[cfg(windows)] _: u32) {}

pub fn settings() -> Settings {
    Settings {
        here: 1,
        #[cfg(windows)]
        there: 2,
    }
}

pub async fn lands(store: &Store) -> Result<u32, String> {
    let first = store.tip()?;
    Ok(first)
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

/// Calls of an async function for which nobody waits, or somebody does behind `seen` or before it.
pub mod futures {
    pub async fn save() {}

    async fn other() {}

    pub fn seen() {}

    pub async fn never() {
        let _work = save();
        other().await;
        seen();
    }

    pub async fn behind() {
        let work = save();
        seen();
        work.await;
    }

    pub async fn before() {
        save().await;
        seen();
    }

    pub fn dropped() {
        drop(save());
        seen();
    }
}

/// Functions that run by their own name, by that of their trait, or by both.
pub mod by_traits {
    use super::Home;

    pub const MOST: usize = 9;

    pub fn starts(_: &str) {}

    pub fn takes(_: usize) {}

    pub fn looks() {}

    pub fn begins() {}

    pub trait Runs {
        fn runs(&self, word: &str);

        fn sized(&self, size: usize);

        fn begun(&self) {
            begins();
        }
    }

    pub struct Once;
    pub struct Each;
    pub struct Only;

    impl Runs for Once {
        fn runs(&self, word: &str) {
            starts(word);
        }

        fn sized(&self, size: usize) {
            takes(size);
        }
    }

    impl Runs for Each {
        fn runs(&self, word: &str) {
            starts(word);
        }

        fn sized(&self, size: usize) {
            takes(size);
        }

        fn begun(&self) {}
    }

    impl Runs for Only {
        fn runs(&self, word: &str) {
            starts(word);
        }

        fn sized(&self, size: usize) {
            takes(size);
        }
    }

    pub fn sizes(once: &Once, each: &Each, size: usize) {
        each.sized(size);
        if size <= MOST {
            once.sized(size);
        }
    }

    pub fn any_sized(one: &dyn Runs, size: usize) {
        if size <= MOST {
            one.sized(size);
        }
    }

    pub fn once(one: &Once, home: &Home) {
        looks();
        one.runs(&home.path());
        one.begun();
    }

    pub fn every_one(all: &[Each]) {
        for one in all {
            one.runs("fixed");
            one.begun();
        }
    }

    fn any<R: Runs>(one: &R) {
        one.runs("fixed");
    }

    pub fn any_in_a_loop(all: &[Each]) {
        for one in all {
            any(one);
        }
    }
}

/// Loops that come to what they lead to on each round, and loops that may not.
pub mod rounds {
    use std::cell::OnceCell;

    pub fn acts() {}

    pub fn looks() -> Result<(), ()> {
        Ok(())
    }

    pub enum Ask {
        Show,
        Act,
    }

    fn by_case(ask: &Ask) {
        match ask {
            Ask::Show => {}
            Ask::Act => acts(),
        }
    }

    pub fn each_case() {
        for ask in [Ask::Show, Ask::Show] {
            by_case(&ask);
        }
    }

    fn after_a_failure() -> Result<(), ()> {
        looks()?;
        acts();
        Ok(())
    }

    pub fn each_start() {
        for _ in 0..3 {
            let _ = after_a_failure();
        }
    }

    fn after_a_refusal(ask: &Ask) -> Result<(), ()> {
        let Ask::Act = ask else {
            return Err(());
        };
        acts();
        Ok(())
    }

    fn refused(ask: &Ask) -> Result<(), ()> {
        after_a_refusal(ask)
    }

    pub fn each_refusal() {
        for ask in [Ask::Show, Ask::Show] {
            assert!(refused(&ask).is_err());
        }
    }

    pub fn around_itself(all: &[Ask]) {
        for ask in all {
            if let Ask::Act = ask {
                acts();
            }
        }
    }

    pub fn around_its_closure(all: &[Option<u8>]) {
        for one in all {
            one.map(|_| acts());
        }
    }

    fn always(ask: &Ask) -> u8 {
        let one = match ask {
            Ask::Show => 1,
            Ask::Act => 2,
        };
        acts();
        if one == 1 { 3 } else { 4 }
    }

    pub fn each_always(all: &[Ask]) {
        for ask in all {
            always(ask);
        }
    }

    fn or_ends(ask: &Ask) {
        if let Ask::Show = ask {
            panic!("no");
        }
        acts();
    }

    pub fn each_or_ends(all: &[Ask]) {
        for ask in all {
            or_ends(ask);
        }
    }

    fn by_a_closure() {
        acts();
    }

    pub fn for_each(all: &[Ask]) {
        all.iter().for_each(|_| by_a_closure());
    }

    fn by_an_iterator() {
        acts();
    }

    pub fn mapped(all: &[Ask]) {
        for _ in all.iter().map(|_| by_an_iterator()) {}
    }

    fn skipped() {
        acts();
    }

    pub fn each_skipped(all: &[Ask]) {
        for ask in all {
            if let Ask::Show = ask {
                continue;
            }
            skipped();
        }
    }

    fn inner() {
        acts();
    }

    pub fn each_inner(all: &[Vec<Ask>]) {
        for some in all {
            if some.len() > 3 {
                for _ in some {
                    inner();
                }
            }
        }
    }

    fn behind_a_loop() {
        acts();
    }

    pub fn each_behind_a_loop(all: &[Vec<Ask>]) {
        for some in all {
            for _ in some {
                let _ = looks();
            }
            behind_a_loop();
        }
    }

    fn until_a_failure() {
        acts();
    }

    pub fn each_until_a_failure(all: &[Ask]) -> Result<(), ()> {
        for _ in all {
            looks()?;
            until_a_failure();
        }
        Ok(())
    }

    fn made_once() {
        acts();
    }

    pub fn each_made_once(all: &[Ask], kept: &OnceCell<()>) {
        for _ in all {
            kept.get_or_init(|| made_once());
        }
    }

    fn by_both(ask: &Ask) {
        if let Ask::Act = ask {
            by_one();
        }
    }

    fn by_one() {
        acts();
    }

    pub fn each_by_both(all: &[Ask]) {
        for ask in all {
            by_both(ask);
            by_one();
        }
    }

    fn by_none(ask: &Ask) {
        if let Ask::Act = ask {
            acts();
        }
    }

    pub fn no_loop() {
        by_none(&Ask::Act);
    }

    fn ends_by_failure() -> Result<(), ()> {
        looks()?;
        acts();
        Ok(())
    }

    fn hands_it_on() -> Result<(), ()> {
        ends_by_failure()
    }

    pub fn each_that_ends(all: &[Ask]) -> Result<(), ()> {
        for _ in all {
            hands_it_on()?;
        }
        Ok(())
    }

    fn must_be_good() -> Option<u8> {
        looks().ok()?;
        acts();
        Some(1)
    }

    pub fn each_that_must(all: &[Ask]) {
        for _ in all {
            must_be_good().expect("good");
        }
    }

    fn told_and_passed_over() -> Result<(), ()> {
        looks()?;
        acts();
        Ok(())
    }

    pub fn each_told(all: &[Ask]) {
        for _ in all {
            match told_and_passed_over() {
                Ok(()) => {}
                Err(()) => println!("it failed"),
            }
        }
    }

    fn inside_of_one_that_logs() -> Result<(), ()> {
        looks()?;
        acts();
        Ok(())
    }

    fn logs() {
        if inside_of_one_that_logs().is_err() {
            println!("it failed");
        }
    }

    pub fn each_log(all: &[Ask]) {
        for _ in all {
            logs();
        }
    }

    fn done_or_failed(ask: &Ask) -> Result<(), ()> {
        looks()?;
        if let Ask::Show = ask {
            return Ok(());
        }
        acts();
        Ok(())
    }

    pub fn each_done_or_failed(all: &[Ask]) -> Result<(), ()> {
        for ask in all {
            done_or_failed(ask)?;
        }
        Ok(())
    }

    async fn waited_for() -> Result<(), ()> {
        looks()?;
        acts();
        Ok(())
    }

    pub async fn each_waited_for(all: &[Ask]) -> Result<(), ()> {
        for _ in all {
            waited_for().await?;
        }
        Ok(())
    }

    async fn waited_and_passed_over() -> Result<(), ()> {
        looks()?;
        acts();
        Ok(())
    }

    pub async fn each_passed_over(all: &[Ask]) {
        for _ in all {
            waited_and_passed_over().await.ok();
        }
    }

    fn by_a_list() -> Result<(), ()> {
        looks()?;
        acts();
        Ok(())
    }

    pub fn each_of_a_list(all: &[Ask]) -> Result<(), ()> {
        all.iter().try_for_each(|_| {
            by_a_list()?;
            Ok(())
        })
    }
}
