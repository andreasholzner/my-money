//! The PDF reader, which panics on some broken PDFs, deep in the crates it
//! reads fonts and pages with. Such a PDF is one it cannot read, not a
//! reason to stop the server or a command, nor to print the panic as if
//! either had failed.

use std::cell::Cell;
use std::panic::{self, AssertUnwindSafe};
use std::sync::Once;

thread_local! {
    /// Whether this thread is in the PDF reader, within [`guarded`].
    static READING: Cell<bool> = const { Cell::new(false) };
}

/// What `read` gives, or `None` if the PDF reader panics in it.
pub fn guarded<T>(read: impl FnOnce() -> Option<T>) -> Option<T> {
    READING.set(true);
    let read = panic::catch_unwind(AssertUnwindSafe(read));
    READING.set(false);
    read.ok().flatten()
}

/// Leaves out the panics of the PDF reader that [`guarded`] catches, in
/// whichever crate it panics; any other panic is printed as before.
pub fn quiet() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let default = panic::take_hook();
        panic::set_hook(Box::new(move |info| {
            if !READING.get() {
                default(info);
            }
        }));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panic_of_the_reader_is_a_pdf_it_cannot_read() {
        quiet();
        assert_eq!(guarded::<String>(|| panic!("a broken font")), None);
        assert_eq!(guarded(|| Some(42)), Some(42));
    }

    #[test]
    fn a_panic_after_reading_is_a_panic_still() {
        quiet();
        let _ = guarded::<()>(|| panic!("a broken font"));
        let outside = std::panic::catch_unwind(|| panic!("a bug"));
        assert!(outside.is_err());
        assert!(!super::READING.get());
    }
}
