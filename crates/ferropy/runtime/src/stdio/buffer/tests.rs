use std::{
    collections::VecDeque,
    io::{self, Write as _},
};

use super::{Binary, Buffer, TEXT_CHUNK};
use crate::Python;

#[derive(Default)]
struct Sink {
    output: Vec<u8>,
    steps: VecDeque<io::Result<usize>>,
}

impl io::Write for Sink {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let size = self
            .steps
            .pop_front()
            .unwrap_or(Ok(bytes.len()))?
            .min(bytes.len());
        self.output.extend_from_slice(&bytes[..size]);
        Ok(size)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn binary_respects_release_boundary_rules() {
    for (python, size, written) in [
        (Python::V3_12, 3, 0),
        (Python::V3_12, 4, 0),
        (Python::V3_12, 5, 5),
        (Python::V3_13, 3, 0),
        (Python::V3_13, 4, 4),
        (Python::V3_13, 5, 5),
    ] {
        let mut stream = Binary::new(Vec::new(), 4, python);
        stream.write_all(&vec![b'x'; size]).unwrap();
        assert_eq!(stream.stream.get_ref().len(), written);
        stream.flush().unwrap();
        assert_eq!(stream.stream.get_ref(), &vec![b'x'; size]);
    }
}

#[test]
fn partial_write_buffers_its_remainder_and_retries_without_duplication() {
    let sink = Sink {
        steps: [
            Err(io::ErrorKind::Interrupted.into()),
            Ok(3),
            Err(io::ErrorKind::BrokenPipe.into()),
        ]
        .into(),
        ..Sink::default()
    };
    let mut stream = Binary::new(sink, 4, Python::V3_12);
    stream.write_all(b"abcdef").unwrap();
    assert_eq!(stream.stream.get_ref().output, b"abc");
    assert_eq!(stream.stream.buffer(), b"def");
    assert_eq!(
        stream.flush().unwrap_err().kind(),
        io::ErrorKind::BrokenPipe
    );
    assert_eq!(stream.stream.buffer(), b"def");
    stream.flush().unwrap();
    assert_eq!(stream.stream.get_ref().output, b"abcdef");
}

#[test]
fn failed_direct_text_does_not_remain_buffered() {
    let sink = Sink {
        steps: [Err(io::ErrorKind::BrokenPipe.into())].into(),
        ..Sink::default()
    };
    let mut stream = Buffer::new(sink, 4, Python::V3_12);
    assert!(stream.write_all(&vec![b'x'; TEXT_CHUNK]).is_err());
    assert_eq!(stream.pending, b"");
    assert_eq!(stream.binary.stream.buffer(), b"");
    stream.flush().unwrap();
    assert_eq!(stream.binary.stream.get_ref().output, b"");
}

#[test]
fn failed_flush_keeps_binary_bytes_and_discards_text_batch() {
    let sink = Sink {
        steps: [Err(io::ErrorKind::BrokenPipe.into())].into(),
        ..Sink::default()
    };
    let mut stream = Buffer::new(sink, 4, Python::V3_12);
    stream.write_all(b"abc").unwrap();
    assert!(stream.flush().is_err());
    assert_eq!(stream.pending, b"");
    assert_eq!(stream.binary.stream.buffer(), b"abc");
    stream.flush().unwrap();
    assert_eq!(stream.binary.stream.get_ref().output, b"abc");
}
