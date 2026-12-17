use super::{NAME, check_note};

#[test]
fn rejects_archives_longer_than_an_elf_note() {
    let largest = usize::try_from(u32::MAX).unwrap() - 2 - NAME.len();
    check_note(largest).unwrap();
    let error = check_note(largest + 1).unwrap_err().to_string();
    assert_eq!(
        error,
        "the program's archive takes 4294967296 bytes in an ELF note, which holds at most \
         4294967295"
    );
}
