use std::fs;

#[test]
fn fnv1a_matches_the_reference_vectors() {
    assert_eq!(super::fnv1a(b""), 0xcbf2_9ce4_8422_2325);
    assert_eq!(super::fnv1a(b"a"), 0xaf63_dc4c_8601_ec8c);
    assert_eq!(super::fnv1a(b"foobar"), 0x8594_4171_f739_67e8);
}

// A mixed program runs the host's build script, which needs the host's
// build dependencies.
#[test]
fn mixed_programs_build_with_the_hosts_build_dependencies() {
    let dir = tempfile::tempdir().unwrap();
    let host = dir.path().join("host");
    let cpython = dir.path().join("cpython");
    super::write_mixed(
        dir.path(),
        "program",
        "fn main() {}\n",
        &[],
        &[],
        &host,
        &cpython,
    )
    .unwrap();
    let manifest = fs::read_to_string(dir.path().join("Cargo.toml")).unwrap();
    let manifest: toml::Table = manifest.parse().unwrap();
    let host_manifest: toml::Table = include_str!("../../../host/Cargo.toml.in").parse().unwrap();
    assert_eq!(
        manifest["build-dependencies"],
        host_manifest["build-dependencies"]
    );
    assert_eq!(
        manifest["dependencies"]["pyo3"],
        host_manifest["dependencies"]["pyo3"]
    );
    assert_eq!(
        manifest["package"]["build"].as_str().unwrap(),
        host.join("build.rs").to_str().unwrap()
    );
}

// Each build writes its program's references and their sites, and removes
// those of an earlier build that had more.
#[test]
fn mixed_programs_keep_only_their_references() {
    let dir = tempfile::tempdir().unwrap();
    let (host, cpython) = (dir.path().join("host"), dir.path().join("cpython"));
    let write = |references: &[Vec<u8>], sites: &[String]| {
        super::write_mixed(
            dir.path(),
            "program",
            "fn main() {}\n",
            references,
            sites,
            &host,
            &cpython,
        )
        .unwrap();
    };
    write(
        &[b"first".to_vec(), b"second".to_vec()],
        &["[]".to_owned(), "[]".to_owned()],
    );
    write(&[b"only".to_vec()], &["[only]".to_owned()]);
    for (name, only) in [("references", "only"), ("sites", "[only]")] {
        let files = dir.path().join("src").join(name);
        let mut names: Vec<_> = fs::read_dir(&files)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        assert_eq!(names, ["0"]);
        assert_eq!(fs::read_to_string(files.join("0")).unwrap(), only);
    }
}
