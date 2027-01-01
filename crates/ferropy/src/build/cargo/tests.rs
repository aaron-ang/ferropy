use std::{fs, path::Path};

use cargo_config2::{Config, ResolveOptions};

use super::{only_target, release_flags};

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
    let target = only_target(&config).unwrap();
    let flags = release_flags(&config, &target, dir.path()).unwrap();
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

#[test]
fn several_targets_are_rejected() {
    let first = "aarch64-unknown-linux-gnu";
    let second = "x86_64-unknown-linux-gnu";
    let dir = tempfile::tempdir().unwrap();
    let several = config(
        dir.path(),
        &format!("[build]\ntarget = [\"{first}\", \"{second}\"]\n"),
    );
    insta::assert_snapshot!(only_target(&several).unwrap_err(), @"Cargo's `build.target` setting lists several targets (aarch64-unknown-linux-gnu, x86_64-unknown-linux-gnu), but a build writes one file; set one target");
    let dir = tempfile::tempdir().unwrap();
    let repeated = config(
        dir.path(),
        &format!("[build]\ntarget = [\"{first}\", \"{first}\"]\n"),
    );
    assert_eq!(only_target(&repeated).unwrap().triple(), first);
}
