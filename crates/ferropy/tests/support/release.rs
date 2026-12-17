// Tests that run on one CPython release each. Use `per_release!` instead
// of writing a test per release by hand, so a new release reaches every
// check at once.
//
// Differential codegen tests loop over `RELEASES` inside one test instead,
// so that the programs of every release share one compiled binary and one
// snapshot.

// One test of each check per release, `<check>::python_3_XX`, which runs
// only where `FERROPY_TEST_PYTHON` names that release or nothing. Each
// check is a `fn(&str)` in the calling module that takes the release:
//
//     per_release!(exits_like_cpython, raises_like_cpython);
//
// A check that needs only one release names it, as in
// `per_release!(["3.14" python_3_14]: check)`. Only programs that fall back
// run on the free-threaded builds. A check that also runs on them adds
// `python_3_14t` and `python_3_15t`, as in `per_release!(free_threaded: check)`,
// and one that runs only on them uses `per_release!(free_threaded_only: check)`.
macro_rules! per_release {
    ($($check:ident),* $(,)?) => {
        $crate::support::per_release!(@releases per_release @tests $($check),*);
    };
    (free_threaded: $($check:ident),* $(,)?) => {
        $crate::support::per_release!(@releases per_release @with_free_threaded $($check),*);
    };
    (free_threaded_only: $($check:ident),* $(,)?) => {
        $crate::support::per_release!(@free_threaded per_release @tests $($check),*);
    };
    ($releases:tt: $($check:ident),* $(,)?) => {
        $crate::support::per_release!(@tests $releases $($check),*);
    };
    // Pass the release list to another arm of this macro.
    (@releases $macro:ident @$arm:ident $($args:tt)*) => {
        $crate::support::$macro! {
            @$arm [
                "3.11" python_3_11,
                "3.12" python_3_12,
                "3.13" python_3_13,
                "3.14" python_3_14,
                "3.15" python_3_15,
            ]
            $($args)*
        }
    };
    (@names [$($python:literal $name:ident),* $(,)?]) => {
        [$($python),*]
    };
    // Pass the free-threaded builds' list to another arm of this macro.
    (@free_threaded $macro:ident @$arm:ident $($args:tt)*) => {
        $crate::support::$macro! {
            @$arm [
                "3.14t" python_3_14t,
                "3.15t" python_3_15t,
            ]
            $($args)*
        }
    };
    (@with_free_threaded $releases:tt $($check:ident),*) => {
        $crate::support::per_release!(
            @free_threaded per_release @join $releases $($check),*
        );
    };
    (@join [$($free_threaded:tt)*] [$($releases:tt)*] $($check:ident),*) => {
        $crate::support::per_release!(@tests [$($releases)* $($free_threaded)*] $($check),*);
    };
    (@tests $releases:tt $($check:ident),*) => {$(
        $crate::support::per_release!(@check $check $releases);
    )*};
    (@check $check:ident [$($python:literal $name:ident),* $(,)?]) => {
        mod $check {$(
            #[test]
            #[cfg_attr(
                all(test_python, not(test_python = $python)),
                ignore = "FERROPY_TEST_PYTHON names another release"
            )]
            fn $name() {
                super::$check($python);
            }
        )*}
    };
}

pub(crate) use per_release;

// The supported CPython releases, oldest first. `per_release!` holds the
// list, so the two cannot disagree.
pub const RELEASES: [&str; 5] = per_release!(@releases per_release @names);

// The release whose generated Rust the codegen snapshots show.
pub const SNAPSHOT_RELEASE: &str = "3.12";
