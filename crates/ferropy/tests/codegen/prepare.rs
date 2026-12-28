//! Build what these tests share before CI runs them. See the prepare steps
//! in `.github/workflows`.

use super::native;

#[test]
fn runtime() {
    native::runtime_args();
}
