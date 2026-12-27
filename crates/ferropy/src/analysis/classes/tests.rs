use std::fmt::Write as _;

use indoc::indoc;
use ruff_db::system::SystemPath;
use ruff_python_ast::PythonVersion;

use super::{Base, Classes, Lookup, MemberKind};
use crate::analysis::{self, Purpose};
use crate::program::Program;
use crate::testing;

fn with_classes(files: &[(&str, &str)], check: impl FnOnce(&Classes<'_, '_>)) {
    let directory = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(directory.path()).unwrap();
    testing::write(&root, files);
    let path = root.join(files[0].0);
    let path = SystemPath::from_std_path(&path).unwrap();
    let (db, file) = analysis::open(path, Some(PythonVersion::PY314), Purpose::Inspect).unwrap();
    let program = Program::load(&db, file, path, "__main__", None);
    check(&Classes::collect(&program));
}

fn find(classes: &Classes, name: &str) -> usize {
    let mut named = (0..classes.entries.len()).filter(|&class| label(classes, class) == name);
    let class = named.next().expect("the program defines the class");
    assert_eq!(named.next(), None, "one class is named {name}");
    class
}

fn label<'a>(classes: &Classes<'a, '_>, class: usize) -> &'a str {
    classes.entries[class].statement.name.as_str()
}

// The resolution order of the class `name`, with `*` for an external base.
fn order(classes: &Classes, name: &str) -> Option<String> {
    let order = classes.resolution_order(find(classes, name))?;
    let names = order.iter().map(|base| match base {
        Base::Class(class) => label(classes, *class),
        Base::Exception(name) => name,
        Base::External(_) => "*",
        Base::Unknown => "?",
    });
    Some(names.collect::<Vec<_>>().join(" "))
}

fn members(classes: &Classes, name: &str) -> String {
    let mut text = String::new();
    for member in &classes.entries[find(classes, name)].members {
        let kind = match member.kind {
            MemberKind::Function(_, role) => format!("{role:?}"),
            MemberKind::Value(_) => "Value".to_owned(),
            MemberKind::Declaration => "Declaration".to_owned(),
            MemberKind::Other => "Other".to_owned(),
        };
        writeln!(text, "{}: {kind}", member.name).unwrap();
    }
    text
}

fn assignments(classes: &Classes, name: &str) -> String {
    let mut text = String::new();
    for set in &classes.entries[find(classes, name)].assignments {
        let on = if set.on_class { "class" } else { "instance" };
        writeln!(text, "{} on {on}: {:?}", set.name, set.action).unwrap();
    }
    text
}

#[test]
fn resolution_order_merges_multiple_bases() {
    let source = indoc! {"
        class O: pass
        class A(O): pass
        class B(O): pass
        class C(A, B): pass
        class D(B, object): pass
        class E(C, D): pass
    "};
    with_classes(&[("input.py", source)], |classes| {
        assert_eq!(order(classes, "O").unwrap(), "O");
        assert_eq!(order(classes, "C").unwrap(), "C A B O");
        assert_eq!(order(classes, "D").unwrap(), "D B O");
        assert_eq!(order(classes, "E").unwrap(), "E C A D B O");
    });
}

#[test]
fn inconsistent_bases_have_no_resolution_order() {
    let source = indoc! {"
        class A: pass
        class B(A): pass
        class C(A, B): pass
        class D(C): pass
    "};
    with_classes(&[("input.py", source)], |classes| {
        assert_eq!(order(classes, "C"), None);
        assert_eq!(order(classes, "D"), None);
    });
}

#[test]
fn at_most_one_external_base_has_a_known_order() {
    let source = indoc! {"
        from typing import Any

        class Mixin: pass
        class Number(int): pass
        class Mixed(Number, Mixin): pass
        class Both(Number, str): pass

        def dynamic(base: Any) -> None:
            class Unknown(base): pass
    "};
    with_classes(&[("input.py", source)], |classes| {
        assert_eq!(order(classes, "Mixed").unwrap(), "Mixed Number * Mixin");
        assert_eq!(order(classes, "Both"), None);
        assert_eq!(order(classes, "Unknown"), None);
    });
}

#[test]
fn bases_resolve_across_modules_and_aliases() {
    let files = [
        (
            "input.py",
            indoc! {"
                import base
                from base import Base as Other

                Alias = Other

                class Direct(base.Base): pass
                class Named(Alias): pass
            "},
        ),
        ("base.py", "class Base: pass\n"),
    ];
    with_classes(&files, |classes| {
        assert_eq!(order(classes, "Direct").unwrap(), "Direct Base");
        assert_eq!(order(classes, "Named").unwrap(), "Named Base");
    });
}

#[test]
fn generic_bases_name_their_class() {
    let source = indoc! {"
        class Box[T]: pass
        class Ints(Box[int]): pass
    "};
    with_classes(&[("input.py", source)], |classes| {
        assert_eq!(order(classes, "Ints").unwrap(), "Ints Box");
    });
}

#[test]
fn members_describe_what_a_body_binds() {
    let source = indoc! {"
        import functools

        def flag() -> bool:
            return True

        class C:
            __slots__ = ('a',)
            declared: int
            a = b = 1
            c, d = 1, 2
            e: int = (f := 3)
            __private = 1
            __dunder__ = 1

            def __new__(cls) -> 'C': return super().__new__(cls)
            def method(self) -> None: pass
            @staticmethod
            def static() -> None: pass
            @classmethod
            def build(cls) -> None: pass
            @property
            def size(self) -> int: return 1
            @size.setter
            def size(self, value: int) -> None: pass
            @size.deleter
            def size(self) -> None: pass
            @functools.cache
            def cached(self) -> int: return 1

            class Inner: pass

            if flag():
                g = [h for h in range(3)]
            import os.path as path
            try:
                pass
            except ValueError as error:
                pass
            del g
    "};
    with_classes(&[("input.py", source)], |classes| {
        insta::assert_snapshot!(members(classes, "C"), @"
        __slots__: Value
        declared: Declaration
        a: Value
        b: Value
        c: Other
        d: Other
        f: Other
        e: Value
        _C__private: Value
        __dunder__: Value
        __new__: Static
        method: Method
        static: Static
        build: Class
        size: Getter
        size: Setter
        size: Deleter
        cached: Decorated
        Inner: Other
        g: Value
        path: Other
        error: Other
        g: Other
        ");
    });
}

#[test]
fn assignments_cover_every_receiver_of_the_class() {
    let source = indoc! {"
        class C:
            count = 0

            def __init__(self, other: 'C | None') -> None:
                self.a = 1
                self.b: int
                self.a += 1
                self.__secret = 1
                me = self
                me.c, self.d = 1, 2
                if other is not None:
                    other.a = 2
                for self.e in range(3):
                    pass

            @classmethod
            def reset(cls) -> None:
                cls.count = 0

            def clear(self) -> None:
                del self.a

        class D(C):
            def set(self) -> None:
                self.a = 3

        value = C(None)
        value.a = 4
        C.count = 1
    "};
    with_classes(&[("input.py", source)], |classes| {
        insta::assert_snapshot!(assignments(classes, "C"), @"
        a on instance: Bind
        b on instance: Declare
        a on instance: Augment
        _C__secret on instance: Bind
        c on instance: Bind
        d on instance: Bind
        a on instance: Bind
        e on instance: Bind
        count on class: Bind
        a on instance: Delete
        a on instance: Bind
        count on class: Bind
        ");
        insta::assert_snapshot!(assignments(classes, "D"), @"a on instance: Bind");
    });
}

#[test]
fn built_in_exceptions_have_a_known_order() {
    let source = indoc! {"
        class Mixin: pass
        class Error(ValueError): pass
        class Both(Error, KeyError, Mixin): pass
        class Wrong(Exception, Error): pass
    "};
    with_classes(&[("input.py", source)], |classes| {
        assert_eq!(
            order(classes, "Both").unwrap(),
            "Both Error ValueError KeyError LookupError Exception BaseException Mixin"
        );
        assert_eq!(order(classes, "Wrong"), None);
    });
}

#[test]
fn members_come_from_the_first_class_that_binds_them() {
    let source = indoc! {"
        class A:
            def f(self) -> int: return 1
            def g(self) -> int: return 1

        class B(A):
            f: object
            def g(self) -> int: return 2

        class C(int, A):
            pass

        class D(ValueError, A):
            pass
    "};
    with_classes(&[("input.py", source)], |classes| {
        let owner = |class, name| {
            let (owner, bindings) = classes.member(find(classes, class), name)?;
            assert_eq!(bindings.len(), 1);
            Some(label(classes, owner))
        };
        assert_eq!(owner("B", "f"), Some("A"));
        assert_eq!(owner("B", "g"), Some("B"));
        assert_eq!(owner("B", "missing"), None);
        assert_eq!(owner("C", "f"), None);
        assert_eq!(owner("D", "f"), Some("A"));
    });
}

#[test]
fn related_classes_share_the_storage_of_an_attribute() {
    let source = indoc! {"
        class Base:
            def __init__(self) -> None:
                self.size = 1

        class Left(Base):
            size = 2
            own = 1

        class Right(Base):
            def __init__(self) -> None:
                self.own = 1

        class Leaf(Left): pass
        class Other:
            size = 1
    "};
    with_classes(&[("input.py", source)], |classes| {
        let class = |name| find(classes, name);
        let home = |name, attribute| classes.home(class(name), attribute);
        for name in ["Base", "Left", "Right", "Leaf"] {
            assert_eq!(home(name, "size"), class("Base"), "{name}");
        }
        assert_eq!(home("Other", "size"), class("Other"));
        assert_eq!(home("Leaf", "own"), class("Left"));
        assert_eq!(home("Right", "own"), class("Right"));
        assert_eq!(classes.sharing(class("Leaf"), "size").count(), 2);
    });
}

#[test]
fn super_looks_past_the_class_whose_body_holds_it() {
    let source = indoc! {"
        class Base:
            def go(self) -> None: pass

        class Middle(Base):
            def go(self) -> None: pass

        class Leaf(Middle):
            def go(self) -> None: pass
    "};
    with_classes(&[("input.py", source)], |classes| {
        let class = |name| find(classes, name);
        let owner = |defining| match classes.lookup_after(class("Leaf"), class(defining), "go") {
            Lookup::Function { owner, .. } => Some(label(classes, owner)),
            _ => None,
        };
        assert_eq!(owner("Leaf"), Some("Middle"));
        assert_eq!(owner("Middle"), Some("Base"));
        assert_eq!(owner("Base"), None);
    });
}
