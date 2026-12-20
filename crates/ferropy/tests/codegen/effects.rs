use crate::support;

support::per_release!(effect_summaries_match_cpython);

fn effect_summaries_match_cpython(release: &str) {
    let mut command = support::cpython(release);
    command.args(["-I", "-c", include_str!("../fixtures/effect_summaries.py")]);
    assert_eq!(support::stdout(&mut command).trim(), "verified");
}

#[test]
fn experimental_facts_do_not_relax_strict_imports() {
    insta::assert_snapshot!(support::errors(&support::rejection(
        "import threading\nimport multiprocessing\nimport asyncio\n",
        &[],
    )), @"
    error[unsupported-syntax]: importing `threading` from outside the source root is not supported yet
     --> input.py:1:8
      |
    1 | import threading
      |        ^^^^^^^^^
    2 | import multiprocessing
    3 | import asyncio
      |

    error[unsupported-syntax]: importing `multiprocessing` from outside the source root is not supported yet
     --> input.py:2:8
      |
    1 | import threading
    2 | import multiprocessing
      |        ^^^^^^^^^^^^^^^
    3 | import asyncio
      |

    error[unsupported-syntax]: importing `asyncio` from outside the source root is not supported yet
     --> input.py:3:8
      |
    1 | import threading
    2 | import multiprocessing
    3 | import asyncio
      |        ^^^^^^^

    info[fallback]: the top level of `__main__` needs the interpreter: it has an error
     --> input.py:1:8
      |
    1 | import threading
      |        ^^^^^^^^^
    2 | import multiprocessing
    3 | import asyncio
      |
    ");
}
