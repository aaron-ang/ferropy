use indoc::indoc;
use ruff_db::system::SystemPath;

use super::{HirClassRole, HirFunctionKind, HirLiteral, HirParameterKind, HirProgram};
use crate::analysis::{self, Purpose, classes::Classes};
use crate::program::Program;
use crate::rust_type::RustType;
use crate::testing;

fn lower(source: &str, library: bool) -> (tempfile::TempDir, bool) {
    let dir = tempfile::tempdir().unwrap();
    testing::write(dir.path(), &[("sample.py", source)]);
    let path = dir.path().join("sample.py");
    let path = SystemPath::from_std_path(&path).unwrap();
    let (db, file) = analysis::open(path, None, Purpose::Emit).unwrap();
    let program = Program::load(&db, file, path, "sample", None);
    let classes = Classes::collect(&program);
    let hir = HirProgram::lower(&program, &classes, library);
    let ok = !hir.modules.is_empty();
    (dir, ok)
}

#[test]
fn lowers_functions_parameters_and_nested_defs() {
    let dir = tempfile::tempdir().unwrap();
    testing::write(
        dir.path(),
        &[(
            "sample.py",
            indoc! {"
                def add(a: int, /, b: float = 1.5, *, c: str) -> float:
                    '''Add values.'''
                    def inner(x: int) -> int:
                        return x + a
                    return float(inner(1)) + b

                async def fetch(url: str) -> str:
                    return url

                def counter(n: int) -> int:
                    yield n
            "},
        )],
    );
    let path = dir.path().join("sample.py");
    let path = SystemPath::from_std_path(&path).unwrap();
    let (db, file) = analysis::open(path, None, Purpose::Emit).unwrap();
    let program = Program::load(&db, file, path, "sample", None);
    let classes = Classes::collect(&program);
    let hir = HirProgram::lower(&program, &classes, true);

    assert_eq!(hir.modules.len(), 1);
    let module = &hir.modules[0];
    assert_eq!(module.name, "sample");
    assert_eq!(module.functions.len(), 3);

    let add = &module.functions[0];
    assert_eq!(add.name, "add");
    assert_eq!(add.kind, HirFunctionKind::Sync);
    assert!(add.exported);
    assert_eq!(add.params.len(), 3);
    assert_eq!(add.params[0].kind, HirParameterKind::PositionalOnly);
    assert_eq!(add.params[0].ty, Some(RustType::Int));
    assert_eq!(add.params[1].kind, HirParameterKind::Positional);
    assert_eq!(add.params[1].ty, Some(RustType::Number));
    assert!(add.params[1].default.is_some());
    assert_eq!(add.params[2].kind, HirParameterKind::KeywordOnly);
    assert_eq!(add.params[2].ty, Some(RustType::String));
    assert_eq!(add.returns.ty, Some(RustType::Number));
    assert_eq!(add.nested.len(), 1);
    assert_eq!(add.nested[0].key, "add.<locals>.inner");

    assert_eq!(
        module.functions[1].kind,
        HirFunctionKind::Async {
            resists_exit: false
        }
    );
    assert_eq!(module.functions[2].kind, HirFunctionKind::Generator);
}

#[test]
fn lowers_classes_globals_and_exports() {
    let dir = tempfile::tempdir().unwrap();
    testing::write(
        dir.path(),
        &[(
            "sample.py",
            indoc! {"
                from dataclasses import dataclass
                from enum import Enum
                from typing import Final

                LIMIT: Final[int] = 42
                total = 0

                @dataclass(frozen=True)
                class Point:
                    x: int
                    y: int = 0

                    def sum(self) -> int:
                        return self.x + self.y

                class Color(Enum):
                    RED = 1

                class CustomError(Exception):
                    pass

                def public_fn(value: int) -> int:
                    '''Compute value.'''
                    return value

                def _private_fn(value: int) -> int:
                    return value
            "},
        )],
    );
    let path = dir.path().join("sample.py");
    let path = SystemPath::from_std_path(&path).unwrap();
    let (db, file) = analysis::open(path, None, Purpose::Emit).unwrap();
    let program = Program::load(&db, file, path, "sample", None);
    let classes = Classes::collect(&program);
    let hir = HirProgram::lower(&program, &classes, true);

    let module = &hir.modules[0];
    assert_eq!(module.globals.len(), 2);
    assert_eq!(module.globals[0].name, "LIMIT");
    assert!(module.globals[0].is_final);
    assert_eq!(module.globals[0].literal, Some(HirLiteral::Int(42)));
    assert_eq!(module.globals[0].ty, Some(RustType::Int));
    assert_eq!(module.globals[1].name, "total");
    assert!(!module.globals[1].is_final);

    assert_eq!(hir.classes.len(), 3);
    assert_eq!(
        hir.classes[0].role,
        HirClassRole::Dataclass {
            frozen: true,
            slots: false,
        }
    );
    assert_eq!(hir.classes[0].fields.len(), 2);
    assert_eq!(hir.classes[0].fields[0].name, "x");
    assert_eq!(hir.classes[0].fields[0].ty, Some(RustType::Int));
    assert!(!hir.classes[0].fields[0].has_default);
    assert!(hir.classes[0].fields[1].has_default);
    assert_eq!(hir.classes[0].methods.len(), 1);
    assert_eq!(hir.classes[0].methods[0].key, "Point.sum");

    assert_eq!(hir.classes[1].role, HirClassRole::Enum);
    assert_eq!(hir.classes[2].role, HirClassRole::Exception);
    assert_eq!(
        hir.classes[2].exception_bases,
        ["Exception", "BaseException"]
    );

    assert_eq!(hir.exports.len(), 1);
    assert_eq!(hir.exports[0].name, "public_fn");
    assert_eq!(hir.exports[0].symbol, "ferropy_sample_public_fn");
    assert_eq!(hir.exports[0].doc, "Compute value.");
    assert!(hir.exports[0].c_abi_return.is_some());

    let (_dir, ok) = lower("pass\n", false);
    assert!(ok);
}
