use std::io::{self, Write as _};

use super::{text_mode, write};
use crate::Python;
use crate::stdio::buffer::Buffer;

#[test]
fn text_mode_ends_every_line_with_crlf() {
    assert_eq!(text_mode("42"), "42");
    assert_eq!(text_mode("a\nb\n"), "a\r\nb\r\n");
    assert_eq!(text_mode("\n\n"), "\r\n\r\n");
    assert_eq!(text_mode("a\r\n"), "a\r\r\n");
}

#[test]
fn newline_translation_preserves_argument_write_boundaries() {
    struct Closed;

    impl io::Write for Closed {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::ErrorKind::BrokenPipe.into())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    let mut stream = Buffer::new(Closed, 8192, Python::V3_12);
    stream.write_all(b"a").unwrap();
    let left = "x".repeat(4096);
    let right = "y".repeat(4096);
    assert!(write(&mut stream, format_args!("{left} {right}")).is_err());
    stream.flush().unwrap();
}
