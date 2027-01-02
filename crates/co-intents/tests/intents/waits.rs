//! What the tests of async code ask about. Nothing here runs.

use std::{
    future::poll_fn,
    pin::{
        Pin,
        pin,
    },
};

pub struct Home;
impl Home {
    pub fn path(&self) -> String {
        "x".to_owned()
    }
}
pub fn checked() -> Result<(), String> {
    Ok(())
}
pub fn seen() {}
pub fn act(path: &str) {
    let _ = path;
}
async fn rests() {}
pub fn spawn(work: impl Future + 'static) {
    std::mem::forget(Box::pin(work));
}

// A step and a place in one function, with an `.await` between them.
pub async fn across() {
    seen();
    rests().await;
    act("a");
}
pub async fn across_wrongly() {
    rests().await;
    act("a");
    seen();
}
pub async fn across_late() {
    act("a");
    rests().await;
    seen();
}
pub async fn across_one_way(first: bool) {
    if first {
        seen();
    }
    rests().await;
    act("a");
}

// A step in a function that is waited for.
async fn sees() {
    rests().await;
    seen();
}
async fn sees_perhaps(first: bool) {
    if first {
        seen();
    }
}
async fn sees_deeper() {
    sees().await;
}
pub async fn inside() {
    sees().await;
    act("a");
}
pub async fn inside_deeper() {
    sees_deeper().await;
    act("a");
}
pub async fn inside_one_way(first: bool) {
    sees_perhaps(first).await;
    act("a");
}
pub async fn inside_later() {
    act("a");
    sees().await;
}
pub async fn kept_first() {
    let work = sees();
    rests().await;
    work.await;
    act("a");
}
pub async fn kept_too_long() {
    let work = sees();
    act("a");
    work.await;
}
pub async fn in_a_block() {
    async { seen() }.await;
    act("a");
}
pub async fn by_a_method(one: &Ours) {
    one.sees().await;
    act("a");
}
pub trait Sees {
    fn sees(&self) -> impl Future<Output = ()>;
}
pub struct Ours;
impl Sees for Ours {
    async fn sees(&self) {
        seen();
    }
}

// Whoever waits for a function has done the step, or not.
async fn acts_behind() {
    act("a");
}
pub async fn sees_then_waits() {
    seen();
    acts_behind().await;
}
async fn acts_before() {
    act("a");
}
pub async fn waits_then_sees() {
    let work = acts_before();
    work.await;
    seen();
}
async fn acts_for_two() {
    act("a");
}
pub async fn first_of_two() {
    seen();
    acts_for_two().await;
}
pub async fn second_of_two() {
    acts_for_two().await;
}
async fn acts_late() {
    act("a");
}
pub async fn makes_it_early() {
    let work = acts_late();
    seen();
    work.await;
}

// Not known: nobody waits, somebody else does, or two run side by side.
pub async fn not_waited() {
    let _work = sees();
    rests().await;
    act("a");
}
pub trait Acts {
    fn acts_by_a_trait(&self);
}
pub struct Acting;
impl Acts for Acting {
    fn acts_by_a_trait(&self) {
        act("a");
    }
}
pub async fn waits_behind_any(one: &dyn Acts) {
    one.acts_by_a_trait();
    rests().await;
    seen();
}
pub async fn handed_on() {
    spawn(sees());
    act("a");
}
pub async fn beside() {
    let (mut one, mut two) = (pin!(sees()), pin!(rests()));
    poll_fn(|cx| {
        let first = one.as_mut().poll(cx);
        let _ = two.as_mut().poll(cx);
        first
    })
    .await;
    act("a");
}
pub async fn asked_once() {
    let mut work = pin!(sees());
    poll_fn(|cx| {
        let _ = work.as_mut().poll(cx);
        std::task::Poll::Ready(())
    })
    .await;
    act("a");
}
pub async fn of_either(first: bool) {
    let work: Pin<Box<dyn Future<Output = ()>>> = match first {
        true => Box::pin(sees()),
        false => Box::pin(rests()),
    };
    work.await;
    act("a");
}
pub async fn of_two_alike(first: bool) {
    let work = if first { sees() } else { sees() };
    work.await;
    act("a");
}
pub async fn of_two_perhaps(first: bool) {
    let work = if first {
        sees_perhaps(true)
    } else {
        sees_perhaps(false)
    };
    work.await;
    act("a");
}
fn sees_and_makes() -> impl Future<Output = ()> {
    seen();
    async {}
}
pub async fn of_one_that_works() {
    sees_and_makes().await;
    act("a");
}
async fn acts_somewhere() {
    act("a");
}
pub async fn starts_it() {
    seen();
    spawn(acts_somewhere());
}
pub fn asked_by_hand() {
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    let _ = pin!(sees()).as_mut().poll(&mut cx);
    act("a");
}

// Which case the answer gave.
async fn lands() -> Result<u32, String> {
    rests().await;
    Ok(1)
}
async fn checks() -> Result<(), String> {
    rests().await;
    checked()?;
    Ok(())
}
async fn checks_last() -> Result<(), String> {
    hands_on().await
}
async fn hands_on() -> Result<(), String> {
    rests().await;
    checked()
}
async fn forgets() -> Result<(), String> {
    checked().ok();
    Ok(())
}
pub async fn by_case() -> Result<(), String> {
    lands().await?;
    act("a");
    Ok(())
}
pub async fn by_wrong_case() {
    if lands().await.is_err() {
        act("a");
    }
}
pub async fn by_no_case() {
    let _ = lands().await;
    act("a");
}
pub async fn by_case_inside() -> Result<(), String> {
    checks().await?;
    act("a");
    Ok(())
}
pub async fn by_case_deeper() -> Result<(), String> {
    checks_last().await?;
    act("a");
    Ok(())
}
pub async fn by_case_forgotten() -> Result<(), String> {
    forgets().await?;
    act("a");
    Ok(())
}

// What it answers, and what it is given.
async fn answers(home: &Home) -> Result<String, String> {
    rests().await;
    Ok(home.path())
}
async fn same(path: String) -> String {
    rests().await;
    path
}
pub async fn answered(home: &Home) -> Result<(), String> {
    act(&answers(home).await?);
    Ok(())
}
pub async fn same_path(home: &Home) {
    act(&same(home.path()).await);
}
pub async fn same_fixed() {
    act(&same("/tmp".to_owned()).await);
}
pub async fn same_late(home: &Home) {
    let work = same(home.path());
    rests().await;
    act(&work.await);
}
pub fn same_by_hand() {
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    let mut work = pin!(same("/tmp".to_owned()));
    if let std::task::Poll::Ready(path) = work.as_mut().poll(&mut cx) {
        act(&path);
    }
}
async fn given(path: String) {
    rests().await;
    act(&path);
}
pub async fn gives(home: &Home) {
    given(home.path()).await;
}
async fn given_wrongly(path: String) {
    act(&path);
}
pub async fn gives_wrongly() {
    given_wrongly("/tmp".to_owned()).await;
}
pub async fn block_of_given(home: &Home) {
    block(home.path()).await;
    block_of("/tmp".to_owned()).await;
}
async fn block(path: String) {
    act(&async { path }.await);
}
async fn block_of(path: String) -> String {
    async { path }.await
}
pub async fn block_gives(home: &Home) {
    act(&block_of(home.path()).await);
}

pub fn fails_in_a_box() -> Pin<Box<dyn Future<Output = Result<u32, String>>>> {
    Box::pin(async { Err("no".to_owned()) })
}
pub async fn fails(first: bool) -> Result<u32, String> {
    rests().await;
    if first {
        return Err("no".to_owned());
    }
    Ok(1)
}
