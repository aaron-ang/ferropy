//! Build what these tests share before CI runs them. See the prepare steps
//! in `.github/workflows`.

use indoc::indoc;

use super::common::try_build_with;
use crate::support::{self, per_release};

per_release!(free_threaded: interpreter);

// A program with a native function also builds the CPython layer, where the
// release supports it.
fn interpreter(python: &str) {
    let dir = support::test_dir();
    let program = indoc! {"
        def double(n: int) -> int:
            return n * 2

        def untyped(x):
            return x

        print(untyped(double(21)))
    "};
    try_build_with(&dir, program, python, &["--backend", "auto"], &[]).unwrap();
}
