use super::closest;

// Each expected suggestion is what CPython 3.14 reports for an unexpected
// keyword argument.
#[test]
fn matches_cpython_suggestions() {
    let long = "a".repeat(44);
    let longer = "a".repeat(45);
    let cases: [(&str, &[&str], Option<&str>); 11] = [
        ("aa", &["a"], Some("a")),
        ("A", &["a"], Some("a")),
        ("kx", &["kk", "kz", "kw"], Some("kk")),
        ("colour", &["color", "colors"], Some("color")),
        ("verbos", &["verbose", "version"], Some("verbose")),
        ("xyz", &["abc"], None),
        ("Name", &["name", "names"], Some("name")),
        ("lenght", &["length", "height"], Some("length")),
        ("nme", &["name", "nm"], Some("name")),
        ("débit", &["debit", "credit"], Some("debit")),
        (&longer, &[&long], Some(&long)),
    ];
    for (name, candidates, expected) in cases {
        assert_eq!(closest(name, candidates), expected, "{name}");
    }
}

#[test]
fn skips_the_name_itself() {
    assert_eq!(closest("a", &["a"]), None);
}
