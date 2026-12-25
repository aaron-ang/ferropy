use super::star_counts;

#[test]
fn star_unpacking_counts_follow_cpython() {
    assert_eq!(star_counts(255, 8_388_606), None);
    assert!(star_counts(256, 0).is_some());
    assert!(star_counts(0, 8_388_607).is_some());
}
