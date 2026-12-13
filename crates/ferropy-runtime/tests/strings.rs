use ferropy_runtime::{PyInt, strings};

#[test]
fn code_points_and_bounds() {
    let s = "aé🦀";
    assert_eq!(strings::length(s), 3.into());
    assert_eq!(strings::index(s, &(-3).into()).unwrap(), "a");
    for i in [3, -4, i64::MIN, i64::MAX] {
        assert!(strings::index(s, &i.into()).is_err());
    }
    assert!(strings::index(s, &(-PyInt::from(i64::MIN))).is_err());
}
