//! Lines read from standard input.

use std::io::{self, BufRead, ErrorKind};

use crate::{Encoding, Errors, PyBytes, Result, Value, raise};

/// Read one line with its ending, or `None` at the end of input.
///
/// With `universal`, `"\r\n"` and `"\r"` end a line too, and the line gets
/// `"\n"` instead. No state stays outside `reader`, so that every reader of
/// one stream continues where the last one stopped. Input that a nonblocking
/// stream does not have yet counts as the end, as in `CPython`.
///
/// # Errors
/// Returns the error that `reader` gives.
pub(super) fn read_line(reader: &mut impl BufRead, universal: bool) -> io::Result<Option<Vec<u8>>> {
    let mut line = Vec::new();
    if !universal {
        return match reader.read_until(b'\n', &mut line) {
            Err(error) if error.kind() != ErrorKind::WouldBlock => Err(error),
            _ => Ok((!line.is_empty()).then_some(line)),
        };
    }
    loop {
        let available = match reader.fill_buf() {
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            Err(error) if error.kind() == ErrorKind::WouldBlock => &[],
            available => available?,
        };
        if available.is_empty() {
            return Ok((!line.is_empty()).then_some(line));
        }
        let Some(end) = memchr::memchr2(b'\n', b'\r', available) else {
            let length = available.len();
            line.extend_from_slice(available);
            reader.consume(length);
            continue;
        };
        line.extend_from_slice(&available[..end]);
        line.push(b'\n');
        let returned = available[end] == b'\r';
        reader.consume(end + 1);
        if returned && next_byte(reader)? == Some(b'\n') {
            reader.consume(1);
        }
        return Ok(Some(line));
    }
}

fn next_byte(reader: &mut impl BufRead) -> io::Result<Option<u8>> {
    loop {
        match reader.fill_buf() {
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(error) if error.kind() == ErrorKind::WouldBlock => return Ok(None),
            available => return Ok(available?.first().copied()),
        }
    }
}

/// Read a line from standard input, as `input(prompt)` does.
///
/// The prompt is written to standard output, which is then flushed, before
/// the line is read. The returned text has no line ending. As in `CPython`,
/// only Windows ends a line at a `"\r"`.
///
/// # Errors
/// Raises `EOFError` at the end of input, a Unicode decode error for a line
/// that is not UTF-8, and `OSError` when standard input cannot be read.
pub fn input(prompt: Option<Value>) -> Result<String> {
    if let Some(prompt) = &prompt {
        super::print(format_args!("{}", prompt.to_str()?));
    }
    super::flush();
    let line = read_line(&mut io::stdin().lock(), cfg!(windows))
        .map_err(|error| super::os_error(&error, "stdin"))?
        .ok_or_else(|| raise!(EOFError, "EOF when reading a line"))?;
    let mut text = PyBytes::new(&line).decode(Encoding::Utf8, Errors::Strict)?;
    if text.ends_with('\n') {
        text.pop();
    }
    // Its `__del__` may read input too, after this line.
    drop(prompt);
    Ok(text)
}

#[cfg(test)]
mod tests;
