use indoc::indoc;

use super::*;

fn sorted(names: &Names) -> Vec<String> {
    let mut names: Vec<_> = names.iter().map(ToString::to_string).collect();
    names.sort();
    names
}

// Analyse the body of the first loop in `code`.
fn deleted(code: &str) -> (Vec<String>, Vec<String>) {
    let parsed = ruff_python_parser::parse_module(code).unwrap();
    let (Stmt::For(StmtFor { body, .. }) | Stmt::While(StmtWhile { body, .. })) =
        &parsed.suite()[0]
    else {
        panic!("expected a loop");
    };
    let deleted = in_loop(body, &|_| false);
    (sorted(&deleted.repeated), sorted(&deleted.broken))
}

#[test]
fn rebinding_before_the_next_iteration_keeps_a_name() {
    let (repeated, broken) = deleted(indoc! {"
        while c:
            del a, b
            a = 1
            if c:
                b = 2
                break
            b = 3
    "});
    assert!(repeated.is_empty() && broken.is_empty());
}

#[test]
fn exits_decide_where_a_name_is_unbound() {
    let (repeated, broken) = deleted(indoc! {"
        for i in r:
            del a, b, c
            if i:
                continue
            elif i > 1:
                a = 1
                break
            elif i > 2:
                return
            a = b = c = 1
    "});
    assert_eq!(repeated, ["a", "b", "c"]);
    assert_eq!(broken, ["b", "c"]);
}

#[test]
fn nested_loops_may_run_no_iterations() {
    let (repeated, broken) = deleted(indoc! {"
        for i in r:
            for j in r:
                a = 1
                del a
            for j in r:
                del b
                b = 1
            else:
                del c
                break
            for j in r:
                del d
                break
            else:
                d = 1
    "});
    assert_eq!(repeated, ["a", "d"]);
    assert_eq!(broken, ["a", "c", "d"]);
}

#[test]
fn nested_scopes_and_annotations_do_not_rebind() {
    let (repeated, _) = deleted(indoc! {"
        while c:
            del a, b, c, d, e
            ys = [a for a in r]
            f = lambda: (b := 1)
            c: int
            def d(): pass
            class e: pass
    "});
    assert_eq!(repeated, ["a", "b", "c"]);
}

#[test]
fn untranslated_statements_stay_conservative() {
    let (repeated, broken) = deleted(indoc! {"
        while c:
            with x:
                del a
                a = 1
    "});
    assert_eq!(repeated, ["a"]);
    assert_eq!(broken, ["a"]);
}

#[test]
fn an_exception_can_follow_any_deletion_in_a_try_clause() {
    let (repeated, broken) = deleted(indoc! {"
        while c:
            try:
                del a, b, d
                a = b = 1
                if x:
                    break
            except E as e:
                b = 1
            finally:
                d = 1
                del f
    "});
    assert_eq!(repeated, ["a", "e", "f"]);
    assert_eq!(broken, ["e", "f"]);
}

#[test]
fn a_try_statement_that_only_continues_deletes_what_its_clauses_do() {
    let (repeated, broken) = deleted(indoc! {"
        while c:
            try:
                del a
                continue
            except E as e:
                continue
            finally:
                del b
                b = 1
    "});
    assert_eq!(repeated, ["a", "e"]);
    assert_eq!(broken, Vec::<String>::new());
}

#[test]
fn an_except_star_clause_deletes_for_the_next_iteration() {
    let (repeated, broken) = deleted(indoc! {"
        while c:
            try:
                print(a)
            except* ValueError:
                del a
                raise
            except* TypeError:
                print(c)
    "});
    assert_eq!(repeated, ["a"]);
    assert_eq!(broken, Vec::<String>::new());
}
