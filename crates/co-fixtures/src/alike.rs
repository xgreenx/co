//! Comparing records that hold names of changes.

use std::fmt::Debug;

/// Both values as `Debug` writes them. One type for both lets a bare `None` take the type of the other side.
pub fn written_out<T: Debug + ?Sized>(left: &T, right: &T) -> [String; 2] {
    [format!("{left:?}"), format!("{right:?}")]
}

/// Asserts that two records hold the same, field by field and name by name as they were written. It takes the place of
/// `assert_eq!` where a record holds a `Stored` name, which has no equality.
#[macro_export]
macro_rules! assert_alike {
    ($left:expr, $right:expr $(, $($said:tt)+)?) => {{
        let [left, right] = $crate::written_out(&$left, &$right);
        assert_eq!(left, right $(, $($said)+)?);
    }};
}
