use std::fmt::Write as _;

use indoc::formatdoc;

use crate::support;

// Each alias names infinitely many types, so following it never ends.
#[test]
fn recursive_aliases_whose_arguments_grow() {
    let arguments = ["--output-format", "concise", "--python-version", "3.13"];
    let mut reports = String::new();
    for alias in [
        "type N[T] = int | list[N[list[T]]]",
        "type N[T] = int | list['N[list[T]]']",
        "type N[T] = int | list[M[T]]; type M[U] = list[N[tuple[U]]]",
        "type L[S] = list[S]; type N[T] = int | list[N[L[T]]]",
        "type N[T, U = list[T]] = int | list[N[U]]",
        "type N[T] = int | list[M[T]]; type M[T, U = N[list[T]]] = U",
        "type N[*Ts] = int | tuple[N[int, *Ts], ...]",
        "type N[**P] = int | list[N[Concatenate[int, P]]]",
        "N = TypeAliasType('N', 'int | list[N[list[V]]]', type_params=(V,))",
    ] {
        let source = formatdoc! {"
            from typing import Concatenate, TypeAliasType, TypeVar

            V = TypeVar('V')
            {alias}


            def show(x: N[int]) -> None:
                print(x)


            show(1)
        "};
        writeln!(
            reports,
            "{alias}\n{}",
            support::errors(&support::rejection(&source, &arguments))
        )
        .unwrap();
    }
    insta::assert_snapshot!(reports, @"
    type N[T] = int | list[N[list[T]]]
    input.py:4:24: error[unsupported-type] recursive type alias `N` whose type arguments grow is not supported

    type N[T] = int | list['N[list[T]]']
    input.py:4:25: error[unsupported-type] recursive type alias `N` whose type arguments grow is not supported

    type N[T] = int | list[M[T]]; type M[U] = list[N[tuple[U]]]
    input.py:4:48: error[unsupported-type] recursive type alias `M` whose type arguments grow is not supported

    type L[S] = list[S]; type N[T] = int | list[N[L[T]]]
    input.py:4:45: error[unsupported-type] recursive type alias `N` whose type arguments grow is not supported

    type N[T, U = list[T]] = int | list[N[U]]
    input.py:4:37: error[unsupported-type] recursive type alias `N` whose type arguments grow is not supported

    type N[T] = int | list[M[T]]; type M[T, U = N[list[T]]] = U
    input.py:4:24: error[unsupported-type] recursive type alias `N` whose type arguments grow is not supported
    input.py:4:45: error[unsupported-type] recursive type alias `M` whose type arguments grow is not supported

    type N[*Ts] = int | tuple[N[int, *Ts], ...]
    input.py:4:27: error[unsupported-type] recursive type alias `N` whose type arguments grow is not supported

    type N[**P] = int | list[N[Concatenate[int, P]]]
    input.py:4:26: error[unsupported-type] recursive type alias `N` whose type arguments grow is not supported

    N = TypeAliasType('N', 'int | list[N[list[V]]]', type_params=(V,))
    input.py:4:36: error[unsupported-type] recursive type alias `N` whose type arguments grow is not supported
    ");
}
