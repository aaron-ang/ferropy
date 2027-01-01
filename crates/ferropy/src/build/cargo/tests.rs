use std::fs;

use super::release_flags;

#[test]
fn release_flags_precede_the_configured_ones() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join(".cargo")).unwrap();
    fs::write(
        dir.path().join(".cargo/config.toml"),
        "[target.'cfg(all())']\nrustflags = [\"--cfg\", \"configured with a space\"]\n",
    )
    .unwrap();
    let flags = release_flags(dir.path()).unwrap();
    let flags: Vec<_> = flags.split('\x1f').collect();
    for (flags, name) in flags.chunks(2).zip(["/rust", "/cargo", "/target"]) {
        for flag in flags {
            let directory = flag
                .strip_prefix("--remap-path-prefix=")
                .and_then(|flag| flag.strip_suffix(name))
                .and_then(|flag| flag.strip_suffix('='));
            assert!(directory.is_some_and(|dir| !dir.is_empty()), "{flag}");
        }
    }
    // Cargo's own configuration may add flags from outside `dir`.
    assert!(
        flags[6..]
            .windows(2)
            .any(|flags| flags == ["--cfg", "configured with a space"]),
        "{flags:?}"
    );
}
