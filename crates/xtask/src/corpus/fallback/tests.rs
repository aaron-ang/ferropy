use super::*;

#[test]
fn names_the_first_error_of_the_fallback_build() {
    let fallback = "a.py:3:8: error[unsupported-syntax] importing `numpy`, which needs the \
                        compiled extension module `numpy._core`, in a program that runs in the \
                        embedded interpreter is not supported\n";
    let construct = "importing `…`, which needs the compiled extension module `numpy._core`, \
                         in a program that runs in the embedded interpreter is not supported";
    let strict = "a.py:1:1: error[unsupported-syntax] class definition is not supported yet\n\
                      a.py:1:1: info[fallback] `f` needs the interpreter: it has an error\n\
                      warning: the strict gate rejected a.py, so all 2 of its 2 units run from \
                      source in the embedded CPython interpreter\n";
    for stderr in [format!("{strict}{fallback}"), fallback.to_owned()] {
        let rejection = errors(&stderr).lines().find_map(check::parse).unwrap();
        assert_eq!(
            (rejection.code.as_str(), rejection.construct.as_str()),
            ("unsupported-syntax", construct),
            "{stderr}"
        );
    }
}
