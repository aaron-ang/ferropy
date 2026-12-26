#[cfg(windows)]
use std::os::windows::io::{AsHandle as _, AsRawHandle as _};
#[cfg(unix)]
use std::os::{fd::AsFd as _, unix::fs::MetadataExt as _};
use std::{
    fs::File,
    io::{self, BufWriter, Write},
    mem,
};

use crate::Python;

const TEXT_CHUNK: usize = 8192;

struct Binary<W: Write> {
    stream: BufWriter<W>,
    capacity: usize,
}

impl<W: Write> Binary<W> {
    fn new(stream: W, capacity: usize, python: Python) -> Self {
        Self {
            // Before 3.13 CPython buffers exactly-capacity writes too.
            stream: BufWriter::with_capacity(
                capacity + usize::from(python < Python::V3_13),
                stream,
            ),
            capacity,
        }
    }
}

impl<W: Write> Write for Binary<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > self.capacity - self.stream.buffer().len() {
            self.stream.flush()?;
        }
        self.stream.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}

pub(super) struct Buffer<W: Write> {
    binary: Binary<W>,
    pending: Vec<u8>,
}

impl Buffer<File> {
    pub(super) fn stdout(python: Python) -> io::Result<Option<Self>> {
        #[cfg(unix)]
        let stream = File::from(io::stdout().as_fd().try_clone_to_owned()?);
        #[cfg(windows)]
        let stream = {
            let stdout = io::stdout();
            let handle = stdout.as_handle();
            // Detached processes have no stdout; Rust's standard stream discards their writes.
            if handle.as_raw_handle().is_null() {
                return Ok(None);
            }
            File::from(handle.try_clone_to_owned()?)
        };
        let default = if python >= Python::V3_14 {
            128 * 1024
        } else {
            8192
        };
        #[cfg(unix)]
        let block = stream
            .metadata()
            .ok()
            .and_then(|metadata| usize::try_from(metadata.blksize()).ok())
            .filter(|size| *size > 1)
            .unwrap_or(default);
        #[cfg(windows)]
        let block = default;
        let capacity = if python >= Python::V3_14 {
            block.clamp(default, 8 * 1024 * 1024)
        } else {
            block
        };
        Ok(Some(Self::new(stream, capacity, python)))
    }
}

impl<W: Write> Buffer<W> {
    pub(super) fn new(stream: W, capacity: usize, python: Python) -> Self {
        Self {
            binary: Binary::new(stream, capacity, python),
            pending: Vec::new(),
        }
    }

    fn write_pending(&mut self) -> io::Result<()> {
        // TextIOWrapper consumes pending text before the binary write.
        let mut pending = mem::take(&mut self.pending);
        let result = self.binary.write_all(&pending);
        pending.clear();
        self.pending = pending;
        result
    }

    pub(super) fn discard(self) {
        let _ = self.binary.stream.into_parts();
    }
}

impl<W: Write> Write for Buffer<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() >= TEXT_CHUNK {
            self.write_pending()?;
            self.binary.write_all(bytes)?;
        } else {
            self.pending.extend_from_slice(bytes);
            if self.pending.len() >= TEXT_CHUNK {
                self.write_pending()?;
            }
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.write_pending()?;
        self.binary.flush()
    }
}

#[cfg(test)]
mod tests;
