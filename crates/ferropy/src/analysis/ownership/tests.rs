use indoc::indoc;
use ruff_db::system::SystemPath;
use ruff_python_ast::PythonVersion;

use super::{direct, interpret, lower};
use crate::{
    analysis::{self, Purpose},
    program::Program,
    testing,
};

#[test]
fn direct_and_ir_agree_on_aliases_and_barriers() {
    let cases = [
        (
            indoc! {"xs = [1, 2]
            ys = xs
            ys.append(3)
            xs
            xs = [7]
            ys.append(4)
            xs
            ys
        "},
            0,
            false,
        ),
        ("xs = [1]\nys = xs\nys.append(2)\nys\n", 1, false),
        ("xs = [1]\nys = xs\nxs\nys\n", 0, false),
        ("xs = [1]\nys = xs\ngrid = [xs]\nprint(ys)\n", 0, true),
        ("xs = [1]\nys = xs\nunknown(ys)\n", 0, true),
        ("xs = [1]\nys = xs\nif True:\n    ys.append(2)\n", 0, true),
        ("xs = [1]\nys = xs\nprint(ys)\n", 0, true),
        ("xs: list[int] = unknown()\nprint(xs)\n", 0, true),
        (
            "value: int = unknown()\nxs = [value]\nys = xs\nprint(ys)\n",
            0,
            true,
        ),
    ];
    for (source, moves, unknown) in cases {
        let dir = tempfile::tempdir().unwrap();
        testing::write(dir.path(), &[("input.py", source)]);
        let path = dunce::canonicalize(dir.path().join("input.py")).unwrap();
        let path = SystemPath::from_std_path(&path).unwrap();
        let (db, file) = analysis::open(path, Some(PythonVersion::PY314), Purpose::Emit).unwrap();
        let program = Program::load(&db, file, path, "__main__", path.parent());
        let module = &program.modules[0];
        let statements = module.parsed.suite();
        let ir = lower(&module.model, statements);
        let a = direct(&module.model, statements);
        let b = interpret(&ir);
        assert_eq!(a, b, "{source}");
        assert_eq!(a.moves.len(), moves, "{source}");
        assert_eq!(!a.unknown.is_empty(), unknown, "{source}");
        assert!(ir.iter().all(|op| !op.range.is_empty()));
    }
}
