use std::{fs, path::Path};

use cargo_config2::{Config, ResolveOptions};

use super::release_flags;

// The configuration of a directory with `text` as its Cargo settings, apart
// from the variables and the Cargo home of whoever runs the tests.
fn config(dir: &Path, text: &str) -> Config {
    fs::create_dir(dir.join(".cargo")).unwrap();
    fs::write(dir.join(".cargo/config.toml"), text).unwrap();
    let options = ResolveOptions::default()
        .env([] as [(&str, &str); 0])
        .cargo_home(dir.join("home"));
    Config::load_with_options(dir, options).unwrap()
}

#[test]
fn release_flags_precede_the_configured_ones() {
    let dir = tempfile::tempdir().unwrap();
    let config = config(
        dir.path(),
        "[target.'cfg(all())']\nrustflags = [\"--cfg\", \"configured with a space\"]\n",
    );
    let flags = release_flags(&config, dir.path()).unwrap();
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
    assert_eq!(flags[6..], ["--cfg", "configured with a space"]);
}
