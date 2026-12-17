use std::{
    fs,
    path::{Path, PathBuf},
};

// A Python program's modules by path, the entry first. A test builds one
// from an inline source, from `(path, source)` pairs, or from a fixture.
#[derive(Clone, Debug)]
pub struct Program {
    modules: Vec<(String, String)>,
}

impl Program {
    // The program in `tests/fixtures/<dir>`, with `entry` first and every
    // other `.py` and `.pyi` file below the directory after it, by path.
    pub fn fixture(dir: &str, entry: &str) -> Self {
        let root = fixture(dir);
        let mut paths = Vec::new();
        modules(&root, &root, &mut paths);
        paths.sort_by_key(|path| (path != entry, path.clone()));
        assert_eq!(paths.first().map(String::as_str), Some(entry), "{dir}");
        let modules = paths
            .into_iter()
            .map(|path| {
                let source = fs::read_to_string(root.join(&path)).unwrap();
                (path, source)
            })
            .collect();
        Self { modules }
    }

    // The entry file's path.
    pub fn entry(&self) -> &str {
        &self.modules[0].0
    }

    // The modules by path, the entry first.
    pub fn modules(&self) -> impl Iterator<Item = (&str, &str)> {
        self.modules
            .iter()
            .map(|(path, source)| (path.as_str(), source.as_str()))
    }

    // Write the modules below `dir`.
    pub fn write(&self, dir: &Path) {
        for (path, source) in self.modules() {
            let path = dir.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, source).unwrap();
        }
    }
}

// A program of one module, `input.py`.
impl From<&str> for Program {
    fn from(source: &str) -> Self {
        Self::from([("input.py", source)])
    }
}

impl From<&String> for Program {
    fn from(source: &String) -> Self {
        Self::from(source.as_str())
    }
}

impl From<&[(&str, &str)]> for Program {
    fn from(modules: &[(&str, &str)]) -> Self {
        let modules = modules
            .iter()
            .map(|&(path, source)| (path.to_owned(), source.to_owned()))
            .collect();
        Self { modules }
    }
}

impl<const N: usize> From<[(&str, &str); N]> for Program {
    fn from(modules: [(&str, &str); N]) -> Self {
        Self::from(&modules[..])
    }
}

impl<const N: usize> From<&[(&str, &str); N]> for Program {
    fn from(modules: &[(&str, &str); N]) -> Self {
        Self::from(&modules[..])
    }
}

impl From<&Program> for Program {
    fn from(program: &Program) -> Self {
        program.clone()
    }
}

// The path of `tests/fixtures/<path>`.
pub fn fixture(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(path)
}

// The Python modules below `dir`, by `/`-separated path from `root`.
fn modules(root: &Path, dir: &Path, paths: &mut Vec<String>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            modules(root, &path, paths);
        } else if path
            .extension()
            .is_some_and(|extension| extension == "py" || extension == "pyi")
        {
            let relative = path.strip_prefix(root).unwrap();
            let parts: Vec<_> = relative.iter().map(|part| part.to_str().unwrap()).collect();
            paths.push(parts.join("/"));
        }
    }
}
