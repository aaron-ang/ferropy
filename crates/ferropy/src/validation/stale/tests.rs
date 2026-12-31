//! Pin the gaps in ty's analysis that this module covers. A test fails once ty
//! closes its gap, and its message names the code to change.

use indoc::indoc;

use crate::testing;

const CLOSED: &str = "ty forgets the type of the last assignment when a call can change the value. \
                      When every test with this message fails, delete `stale`.";

#[test]
fn ty_keeps_the_type_of_an_attribute_across_a_call() {
    let value = testing::last_value(indoc! {"
        class Box:
            value: int | None = None

            def fill(self) -> None:
                self.value = 1

        def read(box: Box) -> int | None:
            box.value = None
            box.fill()
            return box.value
    "});
    assert_eq!(value, "None", "{CLOSED}");
}

#[test]
fn ty_keeps_the_type_of_an_item_across_a_call() {
    let value = testing::last_value(indoc! {"
        def fill(items: list[int | None]) -> None:
            items[0] = 1

        def read(items: list[int | None]) -> int | None:
            items[0] = None
            fill(items)
            return items[0]
    "});
    assert_eq!(value, "None", "{CLOSED}");
}
