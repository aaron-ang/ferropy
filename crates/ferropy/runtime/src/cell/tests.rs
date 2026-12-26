use super::Cell;

#[test]
fn handles_share_the_binding() {
    let cell = Cell::new(1);
    let handle = cell.clone();
    cell.set(10);
    assert_eq!(handle.get("n").unwrap(), 10);
}

#[test]
fn unbound_reads_raise_name_error() {
    let cell = Cell::<i64>::default();
    let message = "NameError: cannot access free variable 'n' where it is not associated \
                   with a value in enclosing scope";
    assert_eq!(cell.get("n").unwrap_err().to_string(), message);
    cell.set(1);
    cell.clear();
    assert_eq!(cell.get("n").unwrap_err().to_string(), message);
}
