use std::io::{self, BufRead, BufReader, Cursor, ErrorKind, Read};

use super::read_line;

fn lines(input: &[u8], universal: bool, capacity: usize) -> Vec<Vec<u8>> {
    let mut reader = BufReader::with_capacity(capacity, Cursor::new(input));
    let mut lines = Vec::new();
    while let Some(line) = read_line(&mut reader, universal).expect("reading a cursor succeeds") {
        lines.push(line);
    }
    lines
}

#[test]
fn a_line_ends_at_a_newline_and_keeps_a_carriage_return() {
    assert_eq!(
        lines(b"a\nb\r\nc\rd\n\r\ne", false, 64),
        [&b"a\n"[..], b"b\r\n", b"c\rd\n", b"\r\n", b"e"]
    );
}

#[test]
fn empty_lines_are_kept() {
    assert_eq!(lines(b"\n\n", false, 64), [&b"\n"[..], b"\n"]);
}

#[test]
fn end_of_input_without_a_line_is_none() {
    assert_eq!(lines(b"", false, 64), Vec::<Vec<u8>>::new());
    assert_eq!(lines(b"x", false, 64), [&b"x"[..]]);
}

#[test]
fn a_line_across_buffer_boundaries_is_whole() {
    for capacity in 1..=4 {
        assert_eq!(
            lines(b"ab\r\ncd\n", false, capacity),
            [&b"ab\r\n"[..], b"cd\n"],
            "capacity {capacity}"
        );
    }
}

#[test]
fn stops_after_one_line_and_leaves_the_rest_buffered() {
    let mut reader = BufReader::new(Cursor::new(b"first\nsecond\n".as_slice()));
    assert_eq!(
        read_line(&mut reader, false).unwrap(),
        Some(b"first\n".to_vec())
    );
    assert_eq!(reader.fill_buf().unwrap(), b"second\n");
}

#[test]
fn a_universal_line_ends_at_any_ending_across_buffer_boundaries() {
    for capacity in 1..=4 {
        assert_eq!(
            lines(b"a\nb\r\nc\rd\n\r\r\n\ne\r", true, capacity),
            [
                &b"a\n"[..],
                b"b\n",
                b"c\n",
                b"d\n",
                b"\n",
                b"\n",
                b"\n",
                b"e\n"
            ],
            "capacity {capacity}"
        );
    }
    assert_eq!(lines(b"x", true, 1), [&b"x"[..]]);
    assert_eq!(lines(b"", true, 1), Vec::<Vec<u8>>::new());
}

// A stream that has no more input yet.
struct Pending;

impl Read for Pending {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        Err(ErrorKind::WouldBlock.into())
    }
}

#[test]
fn input_that_a_nonblocking_stream_lacks_is_its_end() {
    for universal in [false, true] {
        for input in ["ab", "a\nb", "a\r"] {
            let mut reader = BufReader::new(input.as_bytes().chain(Pending));
            let mut expected = BufReader::new(input.as_bytes());
            for _ in 0..3 {
                assert_eq!(
                    read_line(&mut reader, universal).unwrap(),
                    read_line(&mut expected, universal).unwrap(),
                    "{input:?} {universal}"
                );
            }
        }
    }
}
