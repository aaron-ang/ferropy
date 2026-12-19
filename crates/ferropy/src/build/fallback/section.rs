//! Store a program's archive in a section of the host: a Mach-O section on
//! Apple silicon, a PE resource or an ELF note, which the host reads from
//! memory. On Intel Macs, libsui appends the archive inside the `__LINKEDIT`
//! segment instead, and the host reads it from its file on every start.
//! Unlike data appended after the code signature, either way leaves the
//! binary signable.

use std::{
    io,
    sync::{Mutex, PoisonError},
};

use anyhow::{Result, bail};
use libsui::{Elf, Macho, PortableExecutable, utils};
use sha2::{Digest, Sha256};

/// The section's name, which the host looks up.
const NAME: &str = "ferropy";

/// Serializes Mach-O writes. On Intel Macs, libsui writes and signs through
/// temporary files that only the process ID names.
static MACHO: Mutex<()> = Mutex::new(());

/// Write the two extraction keys and the length of the first zip before
/// the archives. Include the interpreter in the program key so releases
/// never share a program directory. Sign Mach-O binaries again after writing.
pub(super) fn write(
    host: &[u8],
    stdlib: &[u8],
    program: &[u8],
    output: &mut impl io::Write,
) -> Result<()> {
    let home = Sha256::digest(stdlib);
    let run = Sha256::new()
        .chain_update(home)
        .chain_update(program)
        .finalize();
    let mut data = format!(
        "{}{}{:016x}",
        hex::encode(home),
        hex::encode(run),
        stdlib.len()
    )
    .into_bytes();
    data.reserve(stdlib.len() + program.len());
    data.extend_from_slice(stdlib);
    data.extend_from_slice(program);
    if utils::is_elf(host) {
        check_note(data.len())?;
        Elf::new(host).append(NAME, &data, output)?;
    } else if utils::is_macho(host) {
        let _guard = MACHO.lock().unwrap_or_else(PoisonError::into_inner);
        Macho::from(host.to_vec())?
            .write_section(NAME, data)?
            .build_and_sign(output)?;
    } else if utils::is_pe(host) {
        PortableExecutable::from(host)?
            .write_resource(NAME, data)?
            .build(output)?;
    } else {
        bail!("the host is not an executable that ferropy can extend");
    }
    Ok(())
}

// Fail unless `data` bytes fit an ELF note. libsui writes the note's
// descriptor, the name's length in two bytes, the name and the data, with
// a 32-bit length that it does not check.
fn check_note(data: usize) -> Result<()> {
    let descriptor = 2 + NAME.len() + data;
    if u32::try_from(descriptor).is_err() {
        bail!(
            "the program's archive takes {descriptor} bytes in an ELF note, which holds at most {}",
            u32::MAX
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests;
