//! What counts the calls on the login `gh` holds, where many share it.

/// Hears of each call on the login `gh` holds before it goes out, each page of a list included.
pub trait Meter: Send + Sync {
    /// Counts one more; an error says why it may not go out.
    fn call(&self) -> Result<(), String>;
}
