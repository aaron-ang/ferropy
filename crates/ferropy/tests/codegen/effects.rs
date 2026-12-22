use crate::support;

support::per_release!(free_threaded: effect_summaries_match_cpython);

fn effect_summaries_match_cpython(python: &str) {
    let mut command = support::cpython(python);
    command.args(["-I", "-c", include_str!("../fixtures/effect_summaries.py")]);
    assert_eq!(support::stdout(&mut command).trim(), "verified");
}
