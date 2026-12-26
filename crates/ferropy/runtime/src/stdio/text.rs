use std::{
    borrow::Cow,
    fmt,
    io::{self, Write},
    str,
};

pub(super) fn write(stream: impl Write, text: fmt::Arguments<'_>) -> io::Result<()> {
    Newlines(stream).write_fmt(text)
}

struct Newlines<W>(W);

impl<W: Write> Write for Newlines<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let text = str::from_utf8(bytes)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        self.0.write_all(text_mode(text).as_bytes())?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

fn text_mode(text: &str) -> Cow<'_, str> {
    if text.contains('\n') {
        Cow::Owned(text.replace('\n', "\r\n"))
    } else {
        Cow::Borrowed(text)
    }
}

#[cfg(test)]
mod tests;
