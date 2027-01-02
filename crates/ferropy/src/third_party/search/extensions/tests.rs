use std::{
    cell::{OnceCell, RefCell},
    collections::{BTreeSet, HashMap, HashSet, VecDeque},
    env, fs,
};

use ruff_db::{Db as _, system::SystemPath};
use ruff_python_ast::PythonVersion;
use ty_module_resolver::{FallibleStrategy, ResolverEnvironment, SearchPathSettings};

use super::super::{Search, locate};
use crate::{
    analysis::{self, Purpose},
    testing,
    third_party::{Location, Target, record::Index},
};

const FILES: &[(&str, &str)] = &[
    ("main.py", "pass\n"),
    ("local.py", "VALUE = 2\n"),
    ("early/mod.py", "VALUE = 1\n"),
    ("early/pkg/__init__.py", ""),
    ("early/ns/first.py", ""),
    ("early/blocked/old.py", ""),
    ("early/first.py", ""),
    (
        "early/first-1.dist-info/RECORD",
        "first.py,,\nblocked/old.py,,\nns/first.py,,\n",
    ),
    ("late/blocked/__init__.py", ""),
    ("late/mod.so", ""),
    ("late/local.so", ""),
    ("late/pkg/__init__.py", ""),
    ("late/pkg/extra.py", ""),
    ("late/ns/second.py", ""),
    ("late/last.py", ""),
    (
        "late/last-1.dist-info/RECORD",
        "last.py,,\nmod.so,,\nlocal.so,,\npkg/__init__.py,,\npkg/extra.py,,\nns/second.py,,\n",
    ),
];

const NATIVE: &[(&str, &str)] = &[
    ("early/native.so", ""),
    ("early/nativepkg/__init__.so", ""),
    ("late/native.abi3.so", ""),
    ("late/nativepkg/extra.py", ""),
    (
        "early/first-1.dist-info/RECORD",
        "first.py,,\nnative.so,,\nnativepkg/__init__.so,,\n",
    ),
    (
        "late/last-1.dist-info/RECORD",
        "last.py,,\nnative.abi3.so,,\nnativepkg/extra.py,,\n",
    ),
];

#[test]
fn distribution_files_preserve_search_path_precedence() {
    let temp = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(temp.path()).unwrap();
    testing::write(&root, FILES);
    let entry_path = root.join("main.py");
    let entry_path = SystemPath::from_std_path(&entry_path).unwrap();
    let (db, entry) =
        analysis::open(entry_path, Some(PythonVersion::PY314), Purpose::Emit).unwrap();
    let roots = [root.join("early"), root.join("late")];
    let index = Index::read(&roots).unwrap();
    let settings = SearchPathSettings {
        src_roots: vec![SystemPath::from_std_path(&root).unwrap().to_path_buf()],
        site_packages_paths: roots
            .iter()
            .map(|path| SystemPath::from_std_path(path).unwrap().to_path_buf())
            .collect(),
        ..SearchPathSettings::empty()
    }
    .to_search_paths(db.system(), db.vendored(), &FallibleStrategy)
    .unwrap();
    let resolver = ResolverEnvironment::new(&db, PythonVersion::PY314, settings);
    let target = || unreachable!("shadowed extension must not be inspected");
    let search = Search {
        db: &db,
        root: SystemPath::from_std_path(&root).unwrap(),
        embedded_roots: &[],
        resolver,
        minor: 14,
        missing: &[],
        target: &target,
        decode: &|_| unreachable!("shadowed extension has no source to decode"),
        described: OnceCell::new(),
        stdlib_extensions: HashSet::new(),
        program: HashMap::from([(entry, false)]),
        path: locate::path(
            ty_module_resolver::system_module_search_paths(&db, resolver),
            &[],
        )
        .unwrap(),
        located: RefCell::default(),
        origins: Vec::new(),
        queue: VecDeque::new(),
        seen: HashMap::new(),
        syntax: HashSet::new(),
        reached: vec![
            (
                SystemPath::from_std_path(&roots[0].join("first.py"))
                    .unwrap()
                    .to_path_buf(),
                (Location::Site(1), "first.py".into()),
                0,
            ),
            (
                SystemPath::from_std_path(&roots[1].join("last.py"))
                    .unwrap()
                    .to_path_buf(),
                (Location::Site(2), "last.py".into()),
                0,
            ),
        ],
        extensions: Vec::new(),
        imported: 0,
        required: BTreeSet::new(),
        namespaces: BTreeSet::new(),
        standard_library: BTreeSet::new(),
        rejected: Vec::new(),
        unknown: Vec::new(),
        warnings: Vec::new(),
    };
    let files = search.files(&index).unwrap();
    let early = |name: &str| (Location::Site(1), name.to_owned());
    let late = |name: &str| (Location::Site(2), name.to_owned());
    assert!(!files.contains_key(&late("mod.so")));
    assert!(!files.contains_key(&late("local.so")));
    assert!(!files.contains_key(&late("pkg/extra.py")));
    assert!(!files.contains_key(&late("pkg/__init__.py")));
    assert!(!files.contains_key(&early("blocked/old.py")));
    assert!(files.contains_key(&early("ns/first.py")));
    assert!(files.contains_key(&late("ns/second.py")));
    assert_eq!(fs::read_to_string(&files[&early("first.py")]).unwrap(), "");
    assert!(files.contains_key(&late("last.py")));

    testing::write(&root, NATIVE);
    let native = Target::new(
        PythonVersion::PY314,
        &env::current_exe().unwrap(),
        &[],
        vec![".abi3.so".into(), ".so".into()],
        HashSet::new(),
        false,
        testing::markers(),
    )
    .unwrap();
    assert!(search.described.set(native).is_ok());
    search.located.take();
    let index = Index::read(&roots).unwrap();
    let files = search.files(&index).unwrap();
    assert!(files.contains_key(&early("native.so")));
    assert!(files.contains_key(&early("nativepkg/__init__.so")));
    assert!(!files.contains_key(&late("native.abi3.so")));
    assert!(!files.contains_key(&late("nativepkg/extra.py")));
}
