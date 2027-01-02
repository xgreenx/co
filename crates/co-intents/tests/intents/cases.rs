//! Code that the tests' checks are asked of. `cases.hex` holds the compiler's facts of it.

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
