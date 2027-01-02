//! What the tests of the language's words ask about. Nothing here runs.

use std::time::Duration;

pub struct Home {
    pub root: String,
}
pub struct Row {
    pub id: String,
    pub owner: String,
}
pub enum Kind {
    One,
    Two,
    Three,
}
pub struct Store;
impl Home {
    pub fn path(&self) -> String {
        format!("{}/x", self.root)
    }
}
pub fn checked(row: &Row) -> Result<(), String> {
    if row.id.is_empty() {
        Err("no".into())
    } else {
        Ok(())
    }
}
impl Store {
    pub fn write(&self, path: &str, n: u32) -> Result<u32, String> {
        let _ = path;
        Ok(n)
    }
    pub fn tip(&self) -> Result<u32, String> {
        Ok(1)
    }
}
pub fn good(s: &Store, h: &Home, r: &Row) -> Result<u32, String> {
    checked(r)?;
    let p = h.path();
    s.write(&p, 1)
}
pub fn unchecked(s: &Store, h: &Home) -> Result<u32, String> {
    s.write(&h.path(), 2)
}
pub fn wrong(s: &Store, r: &Row) -> Result<u32, String> {
    checked(r)?;
    s.write("/tmp", 3)
}
pub fn swallowed(s: &Store, h: &Home, r: &Row) {
    if checked(r).is_ok() {
        let _ = s.write(&h.path(), 4);
    }
}
fn inner(s: &Store, p: &str) -> Result<u32, String> {
    s.write(p, 5)
}
pub fn outer(s: &Store, h: &Home, r: &Row) -> Result<u32, String> {
    checked(r)?;
    inner(s, &h.path())
}
pub fn outer2(s: &Store) -> Result<u32, String> {
    inner(s, "fixed")
}
pub fn field(s: &Store, r: &Row) -> Result<u32, String> {
    s.write(&r.owner, 6)
}
pub fn handed(s: &Store, v: Vec<String>) -> Vec<u32> {
    v.iter().filter_map(|p| s.write(p, 7).ok()).collect()
}
pub fn names(k: &Kind) -> u32 {
    match k {
        Kind::One => 1,
        _ => 0,
    }
}
pub fn all(k: &Kind) -> u32 {
    match k {
        Kind::One => 1,
        Kind::Two | Kind::Three => 0,
    }
}
pub fn land(s: &Store) -> Result<u32, String> {
    let a = s.write("a", 8)?;
    let t = s.tip()?;
    Ok(a + t)
}
pub fn each(s: &Store, v: &[String]) -> Result<u32, String> {
    let mut n = 0;
    for p in v {
        n += s.write(p, 9)?;
    }
    s.tip()?;
    Ok(n)
}
pub fn looped(s: &Store, h: &Home) -> Result<u32, String> {
    let mut p = h.path();
    for _ in 0..3 {
        p = format!("{p}/a");
    }
    s.write(&p, 10)
}
pub fn sometimes(s: &Store, h: &Home, b: bool) -> Result<u32, String> {
    let p = if b { h.path() } else { "/fixed".to_string() };
    s.write(&p, 11)
}
fn part(r: Result<u32, String>) -> u32 {
    r.unwrap_or_default()
}
pub fn hidden(s: &Store) -> u32 {
    part(s.write("x", 12))
}
pub fn looked(s: &Store) -> u32 {
    match s.write("x", 13) {
        Ok(n) => n,
        Err(_) => 7,
    }
}
pub struct Bag {
    pub items: Vec<String>,
    pub name: String,
}
pub fn fill(h: &Home) -> Bag {
    let mut b = Bag {
        items: Vec::new(),
        name: String::new(),
    };
    b.items.push(h.path());
    b
}
pub fn lent(s: &Store, b: &Bag) -> Result<u32, String> {
    s.write(&b.items[0], 14)
}
pub fn twice(s: &Store, r: &Row, on: bool) -> Result<u32, String> {
    if on {
        checked(r)?;
    }
    if on { s.write("x", 15) } else { Ok(0) }
}
pub const LONG: Duration = Duration::MAX;
pub const SHORT: Duration = Duration::from_secs(3);
pub struct Db;
impl Db {
    pub fn commit(&self) -> Result<bool, String> {
        Ok(true)
    }
    pub fn tip(&self) -> Result<u32, String> {
        Ok(1)
    }
    pub fn act(&self, p: &str) {
        let _ = p;
    }
    pub fn save(&self) {}
    pub fn wait(&self, d: Duration) {
        let _ = d;
    }
}
pub fn raw() -> String {
    String::new()
}
pub fn clean(s: &str) -> String {
    s.to_owned()
}
pub fn asked(n: u32) -> bool {
    n > 1
}
pub fn owner(n: u32) -> bool {
    n > 2
}
pub fn landed(s: &Db, dry: bool) -> Result<u32, String> {
    let _held = if dry { false } else { s.commit()? };
    let t = s.tip()?;
    Ok(t)
}
pub fn either(s: &Db, a: bool) {
    if a {
        asked(3);
    } else {
        owner(3);
    }
    s.act("a")
}
pub fn neither(s: &Db, a: bool) {
    if a {
        asked(3);
    }
    s.act("b")
}
fn guard(s: &Db) -> Result<(), String> {
    s.commit()?;
    Ok(())
}
pub fn helped(s: &Db) -> Result<(), String> {
    guard(s)?;
    s.act("c");
    Ok(())
}
pub fn mixed(s: &Db) {
    s.act(&format!("{}{}", clean("a"), raw()))
}
pub fn whole(s: &Db, r: &Row) {
    s.act(&clean(&r.id))
}
pub fn long(s: &Db) {
    s.wait(LONG)
}
pub fn max(s: &Db) {
    s.wait(Duration::MAX)
}
pub fn short(s: &Db) {
    s.wait(SHORT)
}
fn taint(p: &mut String) {
    *p = raw();
}
pub fn lent_local(s: &Db) {
    let mut p = clean("a");
    taint(&mut p);
    s.act(&p)
}
pub struct Saves<'a>(pub &'a Db);
impl Drop for Saves<'_> {
    fn drop(&mut self) {
        self.0.save();
    }
}
pub fn dropped(s: &Db) {
    let g = Saves(s);
    s.act("d");
    drop(g);
}
pub fn scoped(s: &Db) {
    let _g = Saves(s);
    s.act("e");
}
pub fn plain(s: &Db) {
    s.act("f");
    s.save();
}
pub fn iterated(s: &Db, v: &[u32]) {
    asked(1);
    v.iter().for_each(|_| s.act("g"));
}
pub fn spawned() {
    asked(1);
    std::thread::spawn(|| Db.act("h"));
}
pub async fn later(s: &Db) {
    s.act("i")
}
pub async fn awaited(s: &Db) {
    later(s).await;
    s.save()
}
pub fn unpolled(s: &Db) {
    let _ = later(s);
    s.save()
}
pub type Job = Box<dyn Fn() + Send + Sync>;
pub fn boxed() -> Job {
    asked(1);
    Box::new(|| Db.act("j"))
}
pub fn shared(v: &mut Vec<std::sync::Arc<dyn Fn()>>) {
    asked(1);
    v.push(std::sync::Arc::new(|| Db.act("k")));
}
pub fn lazy<'a>(s: &'a Db, v: &'a [u32]) -> impl Iterator<Item = ()> + 'a {
    asked(1);
    v.iter().map(move |_| s.act("l"))
}
pub fn used_up(s: &Db, v: &[u32]) -> usize {
    asked(1);
    v.iter().map(|_| s.act("m")).count()
}
pub fn perhaps(s: &Db, row: Option<u32>) {
    row.map(|n| asked(n));
    s.act("n")
}
pub fn by_bool(s: &Db) -> u32 {
    let ok = matches!(s.commit(), Ok(true));
    if !ok {
        return 0;
    }
    s.act("o");
    1
}
pub fn lately(s: &Db, v: &[u32]) -> usize {
    let it = v.iter().map(|_| s.act("p"));
    s.save();
    it.count()
}
pub fn lately_asked(s: &Db, v: &[u32]) -> usize {
    let it = v.iter().map(|_| s.act("q"));
    asked(1);
    it.count()
}
pub fn lately_plain(s: &Db, v: &[u32]) -> usize {
    asked(1);
    let it = v.iter().map(|_| s.act("r"));
    let n = it.count();
    s.save();
    n
}

pub fn by_const(s: &Db) -> Result<bool, String> {
    let done = s.commit();
    if let Ok(true) = done {
        s.act("s");
    }
    done
}
pub fn same_way(s: &Db, k: &Kind) {
    match k {
        Kind::One => {
            asked(1);
        }
        Kind::Two | Kind::Three => {
            owner(1);
        }
    }
    s.act("t")
}
pub fn named_kind(s: &Db) -> &'static Kind {
    s.act("u");
    &Kind::Two
}
pub struct Tip {
    pub at: u32,
    pub log: Vec<u32>,
}
pub fn moved(t: &mut Tip, s: &Db) {
    s.save();
    t.at = 1;
}
pub fn moved_first(t: &mut Tip, s: &Db) {
    t.at = 2;
    s.save();
}
pub fn logged(t: &mut Tip, s: &Db) {
    t.log.push(1);
    s.save();
}
pub fn reads_all(r: &Row) -> usize {
    r.id.len() + r.owner.len()
}
pub fn lists() -> [Kind; 3] {
    [Kind::One, Kind::Two, Kind::Three]
}
pub fn on(s: &Store) -> Result<u32, String> {
    s.write("y", 16)
}
pub fn in_list(s: &Db, v: &[u32]) {
    v.iter()
        .for_each(|n| s.wait(Duration::from_secs(u64::from(*n))))
}
fn asks_some(n: u32) {
    if n > 3 {
        asked(n);
    }
}
pub fn helped_by(s: &Db, n: u32) {
    asks_some(n);
    s.act("v");
}
fn asks_either(n: u32) {
    match n {
        0 => asked(0),
        n => asked(n + 1),
    };
}
pub fn helped_always(s: &Db, n: u32) {
    asks_either(n);
    s.act("w");
}
pub struct Copied;
impl Clone for Copied {
    fn clone(&self) -> Self {
        Self
    }
}
pub fn clones_texts(s: &Db, v: &[String]) {
    let _ = v.iter().map(String::clone).count();
    s.act("x");
}
pub fn clones_ours(s: &Db, v: &[Copied]) {
    let _ = v.iter().map(Copied::clone).count();
    s.act("y");
}
fn other() -> Result<bool, String> {
    Ok(true)
}
fn redo(done: &mut Result<bool, String>) {
    *done = other();
}
pub fn lent_answer(s: &Db) {
    let mut done = s.commit();
    redo(&mut done);
    if done.as_ref().is_ok() {}
    if let Ok(_) = done {
        s.act("z");
    }
}
pub fn swapped_answer(s: &Db) {
    let mut done = s.commit();
    let _first = std::mem::replace(&mut done, other());
    if let Ok(_) = done {
        s.act("aa");
    }
}
pub fn joined_answer(s: &Db, n: u32) {
    let done = if n > 1 { s.commit() } else { other() };
    if let Ok(_) = done {
        s.act("ab");
    }
}
fn guard_by_its_answer(s: &Db) -> Result<(), String> {
    s.commit().map(drop)
}
pub fn helped_by_its_answer(s: &Db) -> Result<(), String> {
    guard_by_its_answer(s)?;
    s.act("ac");
    Ok(())
}
fn guard_of_guards(s: &Db, n: u32) -> Result<u32, String> {
    guard(s)?;
    guard_by_its_answer(s)?;
    Ok(n)
}
pub fn helped_twice(s: &Db, n: u32) {
    if let Ok(n) = guard_of_guards(s, n) {
        s.act(&n.to_string());
    }
}
fn guard_or_not(s: &Db, dry: bool) -> Result<(), String> {
    if !dry {
        s.commit()?;
    }
    Ok(())
}
pub fn helped_or_not(s: &Db, dry: bool) -> Result<(), String> {
    guard_or_not(s, dry)?;
    s.act("ad");
    Ok(())
}
fn guard_as_bool(s: &Db) -> bool {
    if s.commit().is_err() {
        return false;
    }
    true
}
fn guard_by_match(s: &Db) -> bool {
    match s.commit() {
        Ok(_) => true,
        Err(_) => false,
    }
}
pub fn helped_by_bool(s: &Db) {
    if guard_by_match(s) {
        s.act("ae");
    }
}
pub fn helped_by_the_other(s: &Db) {
    if !guard_by_match(s) {
        s.act("af");
    }
}
pub fn helped_by_is_err(s: &Db) {
    if guard_as_bool(s) {
        s.act("ag");
    }
}
fn guard_and_more(s: &Db) -> Result<u32, String> {
    s.commit()?;
    s.tip()
}
pub fn helped_where_more_fails(s: &Db) {
    if guard_and_more(s).is_err() {}
    match guard_and_more(s) {
        Ok(_) => {}
        Err(_) => s.act("ah"),
    }
}
pub fn helped_unasked(s: &Db) {
    let _ = guard(s);
    s.act("ai");
}
fn guard_that_drops(s: &Db) -> Result<(), String> {
    let _ = s.commit();
    Ok(())
}
pub fn helped_by_one_that_drops(s: &Db) -> Result<(), String> {
    guard_that_drops(s)?;
    s.act("aj");
    Ok(())
}
fn guard_again(s: &Db, n: u32) -> Result<(), String> {
    if n > 0 {
        return guard_again(s, n - 1);
    }
    s.commit()?;
    Ok(())
}
pub fn helped_by_one_that_runs_itself(s: &Db, n: u32) -> Result<(), String> {
    guard_again(s, n)?;
    s.act("ak");
    Ok(())
}
fn guard_changed(s: &Db) -> Result<bool, String> {
    let mut done = s.commit();
    redo(&mut done);
    done
}
pub fn helped_by_a_changed_answer(s: &Db) -> Result<(), String> {
    guard_changed(s)?;
    s.act("al");
    Ok(())
}
pub trait Doing<T> {
    fn doing(self, what: &str) -> Result<T, String>;
}
impl<T> Doing<T> for Result<T, String> {
    fn doing(self, what: &str) -> Result<T, String> {
        self.map_err(|why| format!("{what}: {why}"))
    }
}
pub fn through_ours(s: &Db) -> Result<(), String> {
    s.commit().doing("commit")?;
    s.act("am");
    Ok(())
}
fn either_answer<T>(
    one: Result<T, String>,
    other: Result<T, String>,
    n: u32,
) -> Result<T, String> {
    if n > 1 { one } else { other }
}
pub fn through_one_of_two(s: &Db, n: u32) -> Result<(), String> {
    either_answer(s.commit(), other(), n)?;
    s.act("an");
    Ok(())
}
pub fn through_some(s: &Db) -> Option<()> {
    s.commit().ok()?;
    s.act("ao");
    None
}
pub fn by_is_ok(s: &Db) {
    if s.commit().is_ok() {
        s.act("ap");
    }
}
pub fn by_is_err(s: &Db) {
    if !s.commit().is_err() {
        s.act("aq");
    }
}
pub fn by_the_other(s: &Db) {
    if s.commit().is_err() {
        s.act("ar");
    }
}
pub fn none_or_done(s: &Db, n: u32) {
    let done = match n {
        0 => None,
        _ => s.commit().ok(),
    };
    if let Some(_) = done {
        s.act("as");
    }
}
pub fn some_or_done(s: &Db, n: u32) {
    let done = match n {
        0 => Some(true),
        _ => s.commit().ok(),
    };
    if let Some(_) = done {
        s.act("at");
    }
}
pub fn asked_twice(s: &Db) {
    let done = s.commit();
    if done.is_err() {
        s.tip().ok();
    }
    if done.is_ok() {
        s.act("au");
    }
}
pub fn of_nothing(s: &Db) {
    s.act(&String::new());
}
impl Db {
    pub fn found(&self) -> Result<Option<bool>, String> {
        Ok(None)
    }
}
pub fn some_by_a_question_mark(s: &Db) -> Result<(), String> {
    s.found()?;
    s.act("av");
    Ok(())
}
pub fn some_in_ok(s: &Db) -> Result<(), String> {
    if let Some(_) = s.found()? {
        s.act("aw");
    }
    Ok(())
}
pub fn some_by_ok(s: &Db) {
    if let Some(_) = s.found().ok() {
        s.act("ax");
    }
}
fn guard_found(s: &Db) -> Option<Option<bool>> {
    s.found().ok()
}
pub fn some_by_a_helper(s: &Db) -> Option<()> {
    guard_found(s)?;
    s.act("ay");
    None
}
pub fn spawned_in_a_scope(s: &Db) {
    std::thread::scope(|within| {
        within.spawn(|| s.act("az"));
        asked(1);
    });
}
pub fn dropped_in_a_closure(s: &Db, row: Option<u32>) {
    let _ = row.map(|_| -> Result<(), String> {
        s.commit()?;
        Ok(())
    });
}
pub fn asked_by_a_bool(s: &Db) -> Result<(), String> {
    if s.commit().is_err() {
        return Err("no".into());
    }
    Ok(())
}
pub fn asked_for_nothing(s: &Db) {
    s.commit().is_err();
}
pub fn gives_a_lent_one_back(s: &Db) -> Result<bool, String> {
    let _ = s;
    let mut done = Ok(true);
    redo(&mut done);
    done
}
pub fn never_ends(s: &Db, job: &dyn Job2) {
    loop {
        s.act("ba");
        job.run(s);
    }
}
pub trait Job2 {
    fn run(&self, s: &Db);
}
pub struct Saving;
impl Job2 for Saving {
    fn run(&self, s: &Db) {
        s.save();
    }
}
pub trait Later {
    fn sends<'a>(
        &'a self,
    ) -> std::pin::Pin<Box<dyn Future<Output = Result<(), String>> + 'a>>;
}
pub async fn drops_a_later_one(one: &dyn Later) {
    let _ = one.sends().await;
}
pub async fn asks_a_later_one(one: &dyn Later) -> bool {
    one.sends().await.is_ok()
}
pub const MOST: u32 = 100;
pub const AS_MANY: u32 = 100;
pub fn takes_as_many(n: u32) -> u32 {
    n
}
pub fn by_its_name() {
    takes_as_many(MOST);
}
pub fn by_its_value() {
    takes_as_many(100);
}
pub fn by_another_name() {
    takes_as_many(AS_MANY);
}
pub fn by_another_value() {
    takes_as_many(99);
}
pub fn many_unasked(s: &Db, n: u32) {
    if n > 0 {
        let _ = s.commit();
    }
    if n > 1 {
        let _ = s.commit();
    }
    if n > 2 {
        let _ = s.commit();
    }
    if n > 3 {
        let _ = s.commit();
    }
    if n > 4 {
        let _ = s.commit();
    }
    if n > 5 {
        let _ = s.commit();
    }
    if n > 6 {
        let _ = s.commit();
    }
    if n > 7 {
        let _ = s.commit();
    }
    if n > 8 {
        let _ = s.commit();
    }
    if n > 9 {
        let _ = s.commit();
    }
    if n > 10 {
        let _ = s.commit();
    }
    if n > 11 {
        let _ = s.commit();
    }
    if n > 12 {
        let _ = s.commit();
    }
    if n > 13 {
        let _ = s.commit();
    }
    if n > 14 {
        let _ = s.commit();
    }
    if n > 15 {
        let _ = s.commit();
    }
    if n > 16 {
        let _ = s.commit();
    }
    if n > 17 {
        let _ = s.commit();
    }
    if n > 18 {
        let _ = s.commit();
    }
    if n > 19 {
        let _ = s.commit();
    }
    if n > 20 {
        let _ = s.commit();
    }
    if n > 21 {
        let _ = s.commit();
    }
    if n > 22 {
        let _ = s.commit();
    }
    if n > 23 {
        let _ = s.commit();
    }
    if n > 24 {
        let _ = s.commit();
    }
    if n > 25 {
        let _ = s.commit();
    }
    if n > 26 {
        let _ = s.commit();
    }
    if n > 27 {
        let _ = s.commit();
    }
    if n > 28 {
        let _ = s.commit();
    }
    if n > 29 {
        let _ = s.commit();
    }
    if n > 30 {
        let _ = s.commit();
    }
    if n > 31 {
        let _ = s.commit();
    }
    if n > 32 {
        let _ = s.commit();
    }
    if n > 33 {
        let _ = s.commit();
    }
    if n > 34 {
        let _ = s.commit();
    }
    if n > 35 {
        let _ = s.commit();
    }
    if n > 36 {
        let _ = s.commit();
    }
    if n > 37 {
        let _ = s.commit();
    }
    if n > 38 {
        let _ = s.commit();
    }
    if n > 39 {
        let _ = s.commit();
    }
    s.act("bb");
}
pub fn hidden_word(n: u32) -> u32 {
    n
}
#[cfg(windows)]
pub fn reads_the_log(t: &Tip, all: &mut Vec<String>) -> usize {
    all.push(format!("{}", hidden_word(1)));
    t.log.len()
}
pub fn each_again(s: &Db, v: &[u32]) {
    v.iter().for_each(|_| {
        s.act("cc");
        s.save();
    });
}
pub fn each_before(s: &Db, v: &[u32]) {
    v.iter().for_each(|_| {
        s.save();
        s.act("dd");
    });
}
pub fn each_in_turn(s: &Db, v: &[u32]) -> usize {
    v.iter().map(|_| s.act("ee")).inspect(|_| s.save()).count()
}
pub fn each_alone(s: &Db, v: &[u32]) {
    v.iter().for_each(|_| s.act("ff"));
}
pub fn by_bool_before(s: &Db) {
    let mut ok = false;
    if s.commit().is_ok() {
        ok = true;
    }
    if !ok {
        return;
    }
    s.act("gg");
}
pub fn by_bool_given(s: &Db, mut ok: bool) {
    if s.commit().is_err() {
        ok = false;
    }
    if ok {
        s.act("hh");
    }
}
pub fn by_bool_inside(s: &Db, n: u32) {
    if s.commit().is_ok() {
        let few = matches!(n, 1 | 2);
        if few {
            asked(n);
        }
    }
    s.act("ii");
}
pub struct Mark {
    at: u32,
}
impl Mark {
    fn set_at(&mut self) {
        self.at = 2;
    }
    fn set_perhaps(&mut self, n: u32) {
        if n > 1 {
            self.at = n;
        }
    }
}
pub fn set_twice(t: &mut Mark) {
    t.at = 1;
    t.set_at();
}
pub fn set_perhaps_twice(t: &mut Mark, n: u32) {
    t.at = 1;
    t.set_perhaps(n);
}
pub struct Hook {
    run: fn(&Db),
}
fn saves(s: &Db) {
    s.save();
}
fn commits(s: &Db) {
    let _ = s.commit();
}
pub fn hooks() -> [Hook; 2] {
    [Hook { run: saves }, Hook { run: commits }]
}
pub fn hooked(s: &Db, h: &Hook) {
    (h.run)(s);
    s.act("jj");
}
pub fn hooked_and_saved(s: &Db, h: &Hook) {
    (h.run)(s);
    s.save();
    s.act("kk");
}
pub fn hooked_on_one_way(s: &Db, h: &Hook, n: u32) {
    if n > 1 {
        (h.run)(s);
    }
    s.act("ll");
}
pub fn hooked_or_saved(s: &Db, h: &Hook, n: u32) {
    if n > 1 {
        (h.run)(s);
    } else {
        s.save();
    }
    s.act("mm");
}
pub fn hooked_by_name(s: &Db) {
    let run: fn(&Db) = saves;
    run(s);
    s.act("nn");
}
pub fn hooked_or_by_name(s: &Db, h: &Hook, n: u32) {
    if n > 1 {
        (h.run)(s);
    } else {
        let run: fn(&Db) = saves;
        run(s);
    }
    s.act("oo");
}
pub fn hooked_behind(s: &Db, h: &Hook) {
    s.act("pp");
    (h.run)(s);
}
fn runs_again(s: &Db, h: &Hook, n: u32) {
    if n > 0 {
        runs_again(s, h, n - 1);
    }
    (h.run)(s);
}
pub fn hooked_again(s: &Db, h: &Hook) {
    runs_again(s, h, 2);
    s.act("qq");
}
pub fn hooked_and_committed(s: &Db, h: &Hook) {
    (h.run)(s);
    if s.commit().is_ok() {
        s.act("rr");
    }
}
fn below_a_hook(s: &Db) {
    s.act("ss");
}
pub fn hooked_above(s: &Db, h: &Hook, n: u32) {
    if n > 1 {
        (h.run)(s);
    }
    below_a_hook(s);
}
fn is_big(n: u32) -> bool {
    n > 3
}
pub fn by_bool_of_a_call(s: &Db, n: u32) {
    let mut ok = false;
    if s.commit().is_ok() {
        ok = is_big(n);
    }
    if ok {
        s.act("jj");
    }
}
pub fn by_bool_worked_out(s: &Db, n: u32) {
    let mut ok = false;
    if s.commit().is_ok() {
        ok = n > 1;
    }
    if ok {
        s.act("kk");
    }
}
unsafe extern "Rust" {
    safe fn elsewhere(done: Result<bool, String>);
}
pub fn lost_by_a_closure_perhaps(s: &Db) -> Result<bool, String> {
    s.commit().or_else(|_| Ok(false))
}
pub fn lost_elsewhere_perhaps(s: &Db) {
    elsewhere(s.commit());
}
pub fn lost_in_a_closure_perhaps(s: &Db) -> impl FnOnce() {
    let done = s.commit();
    move || drop(done)
}
pub fn lost_behind_ours(s: &Db) {
    let _ = s.commit().doing("commit");
}
pub fn handed_on_behind_ours(s: &Db) -> Result<bool, String> {
    s.commit().doing("commit")
}
pub fn lost_on_a_way(s: &Db, n: u32) -> Result<(), String> {
    let done = s.commit();
    if n > 1 {
        done?;
    }
    Ok(())
}
pub fn lost_on_no_way(s: &Db, n: u32) -> Result<(), String> {
    let done = s.commit();
    if n > 1 {
        done?;
    } else {
        done.map(drop)?;
    }
    Ok(())
}
pub fn lost_by_the_next_one(s: &Db, n: u32) -> Result<(), String> {
    let mut done = s.commit();
    for _ in 0..n {
        done = s.commit();
    }
    done.map(drop)
}
pub fn stands_in(s: &Db, one: Result<bool, String>) -> Result<bool, String> {
    one.or(s.commit())
}
fn guard_or_known(s: &Db, dry: bool) -> Option<bool> {
    if dry {
        let known: Result<bool, String> = Ok(true);
        return known.ok();
    }
    s.commit().ok()
}
pub fn helped_by_a_known_one(s: &Db, dry: bool) {
    if let Some(_) = guard_or_known(s, dry) {
        s.act("ll");
    }
}
pub const WORDY: &str = "xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxone";
pub const AS_WORDY: &str = "xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxtwo";
pub fn takes_a_text(text: &str) -> usize {
    text.len()
}
pub fn by_a_long_one() {
    takes_a_text(AS_WORDY);
}
pub struct Book {
    pub log: Vec<u32>,
}
pub fn lent_at_once(t: &mut Book, s: &Db) {
    t.log.push(1);
    s.save();
}
pub fn lent_before(t: &mut Book, s: &Db) {
    let all = &mut t.log;
    s.save();
    all.push(7);
}
pub fn lent_and_done(t: &mut Book, s: &Db) {
    let all = &mut t.log;
    all.push(8);
    s.save();
}
pub fn lent_by_parts(t: &mut Book, s: &Db) {
    let first = t.log.iter_mut().next();
    s.save();
    if let Some(first) = first {
        *first = 1;
    }
}
fn adds_and_saves(all: &mut Vec<u32>, s: &Db) {
    s.save();
    all.push(9);
}
pub fn lent_to_one_that_saves(t: &mut Book, s: &Db) {
    adds_and_saves(&mut t.log, s);
}
pub fn lent_to_the_caller<'t>(t: &'t mut Book, s: &Db) -> &'t mut Vec<u32> {
    let all = &mut t.log;
    s.save();
    all
}
pub fn lent_around_an_act(t: &mut Book, s: &Db) {
    let all = &mut t.log;
    s.act("mm");
    all.push(10);
}
pub fn lent_in_a_loop(t: &mut Book) {
    let all = &mut t.log;
    for n in 0..3 {
        all.push(n);
    }
}
fn round(n: u32, run: &dyn Fn()) {
    if n > 0 {
        round_again(n - 1, run);
    }
}
fn round_again(n: u32, run: &dyn Fn()) {
    round(n, run);
}
pub fn by_a_round(s: &Db, x: bool) {
    round(1, &|| s.act("nn"));
    if x {
        s.act("oo");
    } else {
        round_again(3, &|| s.act("pp"));
    }
    s.save();
}
fn round_that_runs(n: u32, run: &dyn Fn()) {
    match n {
        0 => run(),
        n => round_that_runs_again(n - 1, run),
    }
}
fn round_that_runs_again(n: u32, run: &dyn Fn()) {
    round_that_runs(n, run);
}
pub fn by_a_round_that_runs(s: &Db) {
    round_that_runs(3, &|| s.act("qq"));
    s.save();
}
pub fn lost_by_err(s: &Db) {
    let _ = s.commit().err();
}
pub fn looked_at_by_err(s: &Db) -> u32 {
    match s.commit().err() {
        Some(_) => 1,
        None => 0,
    }
}
pub fn lost_by_and(s: &Db) {
    let _ = s.commit().and(other());
}
pub fn lost_by_a_loop(s: &Db) {
    for _ in s.commit() {}
}
pub fn looked_at_by_unwrap(s: &Db) -> bool {
    s.commit().unwrap()
}
pub fn kept_in_a_list(s: &Db, all: &mut Vec<Result<bool, String>>) {
    all.push(s.commit());
}
pub fn given_to_no_rule(s: &Db) {
    let _ = std::hint::black_box(s.commit());
}
fn glance(_: &Result<bool, String>) {}
pub fn lent_to_nobody(s: &Db) -> Result<bool, String> {
    let done = s.commit();
    glance(&done);
    done
}
pub fn lent_to_nobody_and_lost(s: &Db) {
    let done = s.commit();
    glance(&done);
}
pub fn lent_and_dropped(s: &Db) -> Result<bool, String> {
    let done = s.commit();
    if let Some(one) = done.as_ref().ok() {
        asked(u32::from(*one));
    }
    done
}
pub fn lent_and_looked_at(s: &Db) -> Result<bool, String> {
    let done = s.commit();
    if done.is_ok() {
        asked(1);
    }
    done
}
pub fn looked_at_on_a_way(s: &Db, n: u32) -> Result<bool, String> {
    let done = s.commit();
    if done.is_ok() && n > 1 {
        return Ok(false);
    }
    done
}
fn sees_again(done: &Result<bool, String>, n: u32) -> bool {
    match n {
        0 => done.is_ok(),
        1 => sees_again(done, 2),
        2 => sees_again(done, 3),
        3 => sees_again(done, 4),
        4 => sees_again(done, 5),
        5 => sees_again(done, 6),
        6 => sees_again(done, 7),
        7 => sees_again(done, 8),
        8 => sees_again(done, 9),
        9 => sees_again(done, 10),
        _ => sees_again(done, 0),
    }
}
pub fn seen_again_and_again(s: &Db) -> bool {
    let done = s.commit();
    sees_again(&done, 1)
}
pub fn unwrapped(s: &Db) {
    s.commit().unwrap();
    s.act("rr");
}
pub fn unwrapped_as_a_failure(s: &Db) {
    let _ = s.commit().unwrap_err();
    s.act("ss");
}
pub fn unwrapped_and_asked(s: &Db) {
    if s.commit().expect("it") {
        s.act("tt");
    }
}
async fn rests() {}
pub async fn waits_in_a_loop(s: &Db) {
    loop {
        s.act("uu");
        rests().await;
    }
}
pub async fn waits_once(s: &Db) {
    s.act("vv");
    rests().await;
}
pub fn named_closure(s: &Db) {
    let send = || s.act("ww");
    asked(1);
    send();
}
pub fn named_closure_before(s: &Db) {
    let send = || s.act("xx");
    send();
    asked(1);
}
pub struct Inside;
impl Clone for Inside {
    fn clone(&self) -> Self {
        Self
    }
}
#[derive(Clone)]
pub struct Derived {
    pub one: Inside,
}
pub struct Refusal(u32);
impl std::fmt::Debug for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&raw())
    }
}
fn sized(n: u32) -> Result<String, Refusal> {
    match n {
        0 => Err(Refusal(n)),
        n => Ok(n.to_string()),
    }
}
pub fn behind_an_own_failure(s: &Db, n: u32) -> Result<(), Refusal> {
    let p = sized(n)?;
    s.act(&p);
    Ok(())
}
pub struct Kept {
    pub one: Result<bool, String>,
    pub n: u32,
}
pub struct Watched {
    pub one: Result<bool, String>,
}
impl Drop for Watched {
    fn drop(&mut self) {
        if self.one.is_err() {
            other().ok();
        }
    }
}
pub struct Outcome(bool);
impl From<Result<bool, String>> for Outcome {
    fn from(done: Result<bool, String>) -> Self {
        Self(done.unwrap_or_default())
    }
}
fn told_of(_: &str) {}
fn maybe(done: &Result<bool, String>, n: u32) {
    if n > 1 && done.is_err() {
        asked(1);
    }
}
fn maybe_says(done: &Result<bool, String>, n: u32) -> bool {
    n > 1 && done.is_err()
}
fn why_of(done: &Result<bool, String>) -> Option<&String> {
    done.as_ref().err()
}
pub fn way_by_itself(s: &Db, n: u32) {
    let done = s.commit();
    if n > 1 && done.is_err() {
        asked(1);
    }
}
pub fn way_by_a_borrow(s: &Db, n: u32) -> bool {
    let done = s.commit();
    let lent = &done;
    if n > 1 {
        return true;
    }
    lent.is_ok()
}
pub fn way_by_its_failure(s: &Db, n: u32) {
    let done = s.commit();
    let why = done.as_ref().err();
    if n > 1
        && let Some(why) = why
    {
        told_of(why);
    }
}
pub fn way_by_ours(s: &Db, n: u32) {
    let done = s.commit();
    maybe(&done, n);
}
pub fn way_by_ours_and_then_all(s: &Db, n: u32) {
    let done = s.commit();
    maybe(&done, n);
    if done.is_err() {
        asked(2);
    }
}
pub fn way_by_what_ours_says(s: &Db, n: u32) {
    let done = s.commit();
    if maybe_says(&done, n) {
        asked(1);
    }
}
pub fn way_by_what_ours_gives(s: &Db, n: u32) {
    let done = s.commit();
    let why = why_of(&done);
    if n > 1 && why.is_some() {
        asked(1);
    }
}
pub fn all_by_what_ours_gives(s: &Db) {
    let done = s.commit();
    if why_of(&done).is_some() {
        asked(1);
    }
}
pub fn way_by_a_part(s: &Db, n: u32) {
    let done = s.commit();
    if n > 1
        && let Err(why) = done
    {
        told_of(&why);
    }
}
pub fn way_by_a_match(s: &Db, n: u32) {
    let done = s.commit();
    if n > 1 {
        match done {
            Ok(_) => {}
            Err(why) => told_of(&why),
        }
    }
}
pub fn all_by_a_match(s: &Db) {
    match s.commit() {
        Ok(_) => {}
        Err(why) => told_of(&why),
    }
}
pub fn way_by_a_bool(s: &Db, n: u32) {
    let bad = s.commit().is_err();
    if n > 1 && bad {
        asked(1);
    }
}
pub fn way_by_a_turned_bool(s: &Db, n: u32) {
    let good = !s.commit().is_err();
    if n > 1 && good {
        asked(1);
    }
}
pub fn all_by_a_turned_bool(s: &Db) -> bool {
    !s.commit().is_err()
}
pub fn way_by_equal(s: &Db, n: u32) {
    let same = s.commit() == Ok(true);
    if n > 1 && same {
        asked(1);
    }
}
pub fn all_by_equal(s: &Db) {
    assert_eq!(s.commit(), Ok(true));
}
pub fn all_by_print(s: &Db, n: u32) -> String {
    let done = s.commit();
    format!("{n} {done:?}")
}
pub fn in_a_pair(s: &Db) {
    let _pair = (s.commit(), 1);
}
pub fn in_a_pair_beside(s: &Db) -> u32 {
    let (_, n) = (s.commit(), 2);
    n
}
pub fn in_a_pair_looked_at(s: &Db) {
    let pair = (s.commit(), 2);
    if pair.0.is_err() {
        asked(pair.1);
    }
}
pub fn in_a_struct(s: &Db) {
    let _kept = Kept {
        one: s.commit(),
        n: 1,
    };
}
pub fn in_a_struct_beside(s: &Db) -> u32 {
    let kept = Kept {
        one: s.commit(),
        n: 1,
    };
    kept.n
}
pub fn in_a_struct_looked_at(s: &Db) -> bool {
    let kept = Kept {
        one: s.commit(),
        n: 1,
    };
    let lent = &kept;
    lent.one.is_ok()
}
pub fn in_a_struct_handed_on(s: &Db) -> Kept {
    Kept {
        one: s.commit(),
        n: 1,
    }
}
fn kept_by(one: Result<bool, String>) -> Kept {
    Kept { one, n: 2 }
}
pub fn in_a_struct_of_ours(s: &Db) -> u32 {
    kept_by(s.commit()).n
}
pub fn in_a_struct_that_looks(s: &Db) {
    let _kept = Watched { one: s.commit() };
}
pub fn in_a_some(s: &Db) {
    let _kept = Some(s.commit());
}
pub fn in_a_some_asked_for(s: &Db) -> bool {
    let kept = Some(s.commit());
    matches!(kept, Some(_))
}
pub fn in_a_field_of_its_own(s: &Db) {
    let mut kept = Kept {
        one: Ok(true),
        n: 1,
    };
    kept.one = s.commit();
    asked(kept.n);
}
pub fn in_a_field_that_stays(s: &Db, kept: &mut Kept) {
    let done = s.commit();
    kept.one = done;
}
pub fn in_a_list_of_its_own(s: &Db) {
    let mut all = Vec::new();
    all.push(s.commit());
}
pub fn in_a_list_it_owns(s: &Db, mut all: Vec<Result<bool, String>>) {
    all.push(s.commit());
}
pub fn in_a_cell_that_stays(s: &Db, kept: &std::cell::Cell<Result<bool, String>>) {
    kept.set(s.commit());
}
pub fn in_a_closure(s: &Db) -> impl FnOnce() -> bool {
    let done = s.commit();
    move || done.is_ok()
}
pub fn by_a_conversion(s: &Db) -> Outcome {
    Outcome::from(s.commit())
}
pub fn by_an_into(s: &Db) -> Outcome {
    s.commit().into()
}
pub fn stands_in_for_another(s: &Db) -> bool {
    other().or(s.commit()).is_ok()
}
pub fn behind_another(s: &Db) -> bool {
    other().and(s.commit()).is_ok()
}
pub fn kept_by_then(s: &Db, n: u32) -> bool {
    (n > 1).then_some(s.commit()).is_some()
}
pub fn by_a_drop(s: &Db) {
    drop((s.commit(), 1));
}
pub fn by_a_copy(s: &Db) -> Result<bool, String> {
    let done = s.commit();
    done.clone()
}
pub fn asked_last(n: u32) -> bool {
    !asked_of(n)
}
fn asked_of(n: u32) -> bool {
    n > 3
}
fn leaves_it(_: bool) {}
pub fn copied_and_asked(n: u32) {
    let big = asked_of(n);
    leaves_it(big);
    if big {
        asked(1);
    }
}
pub fn copied_and_left(n: u32) {
    let big = asked_of(n);
    leaves_it(big);
    leaves_it(big);
}
fn warned(done: &Result<bool, String>) -> bool {
    if done.is_err() {
        told_of("no");
    }
    done.is_ok()
}
fn warned_of(done: Result<bool, String>) -> bool {
    if done.is_err() {
        told_of("no");
    }
    done.is_ok()
}
fn says_of(done: Result<bool, String>) -> bool {
    done.is_ok()
}
pub fn all_by_one_that_warns(s: &Db) {
    let done = s.commit();
    warned(&done);
}
pub fn all_by_one_that_takes_it(s: &Db) {
    warned_of(s.commit());
}
pub fn lost_by_one_that_says(s: &Db) {
    says_of(s.commit());
}
pub fn replaced_and_looked_at(s: &Db) -> bool {
    let mut done = s.commit();
    done = other();
    done.is_ok()
}
pub fn replaced_and_handed_on(s: &Db) -> Result<bool, String> {
    let mut done = s.commit();
    done = other();
    done?;
    Ok(true)
}
pub fn replaced_and_told(s: &Db) -> bool {
    let mut done = s.commit();
    let bad = done.is_err();
    done = other();
    bad && done.is_err()
}
pub fn changed_by_ours(s: &Db) -> Result<bool, String> {
    let mut done = s.commit();
    redo(&mut done);
    done
}
pub fn changed_here(s: &Db) -> Result<bool, String> {
    let mut done = s.commit();
    let lent = &mut done;
    *lent = other();
    done
}
pub fn changed_by_a_swap(s: &Db) -> Result<bool, String> {
    let mut done = s.commit();
    let _ = std::mem::replace(&mut done, other());
    done
}
pub fn looked_at_and_changed(s: &Db) -> bool {
    let mut done = s.commit();
    if done.is_err() {
        asked(1);
    }
    redo(&mut done);
    true
}
pub fn lent_to_be_changed(s: &Db) -> Result<bool, String> {
    let mut done = s.commit();
    if let Ok(one) = done.as_mut() {
        *one = false;
    }
    done
}
pub fn found_and_taken(s: &Db) -> Option<String> {
    let mut found = s.found_one();
    found.take();
    found
}
pub fn by_a_drop_that_looks(s: &Db) {
    drop(Watched { one: s.commit() });
}
impl Db {
    pub fn found_one(&self) -> Option<String> {
        None
    }
}
pub fn changed_by_ours_and_asked(s: &Db) -> bool {
    let mut done = s.commit();
    redo(&mut done);
    done.is_ok()
}
pub fn changed_here_and_asked(s: &Db) -> bool {
    let mut done = s.commit();
    let lent = &mut done;
    *lent = Ok(true);
    lent.is_ok()
}
/// Functions that a stranger calls, and what they do with what they are given.
pub mod doors {
    use std::future::ready;

    pub struct Disk {
        pub root: String,
        pub last: String,
    }
    pub struct Params {
        pub path: String,
        pub count: usize,
    }
    pub struct Holder {
        pub params: Params,
    }
    impl Disk {
        pub fn put(&self, path: &str) -> usize {
            path.len()
        }
        pub fn room(&self, count: usize) -> usize {
            count
        }
        pub fn store(&self, params: &Params) -> usize {
            params.path.len() + params.count
        }
        pub fn two(&self, one: &str, other: &str) -> usize {
            one.len() + other.len()
        }
    }
    pub fn scrubbed(path: &str) -> String {
        path.replace('/', "")
    }
    pub fn as_given(d: &Disk, q: &str) -> usize {
        d.put(q)
    }
    pub fn cleaned(d: &Disk, q: &str) -> usize {
        d.put(&scrubbed(q))
    }
    pub fn given_nothing() -> usize {
        0
    }
    pub fn no_door(d: &Disk, q: &str) -> usize {
        d.put(q)
    }
    pub fn of_its_own(d: &Disk, q: &str) -> usize {
        let _ = q;
        d.put("fixed")
    }
    fn helper(d: &Disk, path: &str) -> usize {
        d.put(path)
    }
    pub fn by_a_helper(d: &Disk, q: &str) -> usize {
        helper(d, q)
    }
    pub fn of_a_field(d: &Disk, p: Params) -> usize {
        d.put(&p.path)
    }
    pub fn of_a_field_set_again(d: &Disk, mut p: Params) -> usize {
        p.path = String::from("fixed");
        d.put(&p.path)
    }
    pub async fn waits(d: &Disk, p: Params) -> usize {
        ready(()).await;
        d.put(&p.path)
    }
    pub fn of_the_disk(d: &Disk, q: &str) -> usize {
        let _ = q;
        d.put(&d.root)
    }
    pub fn kept(d: &Disk, p: Params) -> usize {
        let kept = Holder { params: p };
        d.put(&kept.params.path)
    }
    pub fn as_a_whole(d: &Disk, p: Params) -> usize {
        d.store(&p)
    }
    pub fn whole_cleaned(d: &Disk, p: Params) -> usize {
        d.store(&Params {
            path: scrubbed(&p.path),
            count: 1,
        })
    }
    pub fn one_of_two(d: &Disk, q: &str) -> usize {
        d.two(&scrubbed(q), q)
    }
    pub fn both_of_two(d: &Disk, q: &str) -> usize {
        d.two(&scrubbed(q), &scrubbed(q))
    }
    pub fn looked_at(d: &Disk, n: usize) -> usize {
        if n < 10 { d.room(n) } else { 0 }
    }
    pub fn not_looked_at(d: &Disk, n: usize) -> usize {
        d.room(n)
    }
    impl Disk {
        pub fn by_itself(&self, q: &str) -> usize {
            let _ = q;
            self.put(&self.last)
        }
    }
}
