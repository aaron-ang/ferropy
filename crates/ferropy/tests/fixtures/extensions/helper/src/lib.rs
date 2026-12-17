//! A C library that the extension module links, as wheels vendor them.

/// Add two numbers.
#[unsafe(no_mangle)]
pub extern "C" fn fixture_helper_add(a: i64, b: i64) -> i64 {
    a + b
}
