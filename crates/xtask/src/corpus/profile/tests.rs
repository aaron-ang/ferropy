use std::{env, process};

use super::*;

#[test]
fn finds_imports_and_siblings() {
    let dir = env::temp_dir().join(format!("xtask-profile-{}", process::id()));
    fs::create_dir_all(dir.join("graphs/pkg")).unwrap();
    for file in [
        "graphs/helper.py",
        "graphs/pkg/__init__.py",
        "graphs/pkg/mod.py",
    ] {
        fs::write(dir.join(file), "").unwrap();
    }
    let source = "\
import math
import helper
import numpy as np
from pkg import mod
from pkg import missing
";
    fs::write(dir.join("graphs/program.py"), source).unwrap();
    let profile = profile(&dir, "graphs/program.py", 14).unwrap();
    fs::remove_dir_all(&dir).unwrap();
    let imports: Vec<_> = profile
        .imports
        .iter()
        .map(|module| format!("{} {}", module.origin.label(), module.name))
        .collect();
    assert_eq!(
        imports,
        [
            "first party helper",
            "standard library math",
            "third party numpy",
            "first party pkg",
        ]
    );
    assert_eq!(profile.siblings, ["graphs/helper.py", "graphs/pkg/mod.py"]);
}
