use std::{
    env,
    io::{self, Read as _, Write as _},
    process::{self, Command, Stdio},
};

fn main() {
    let mut source = String::new();
    io::stdin().read_to_string(&mut source).unwrap();
    let source = source.replace(
        "import sys\n",
        "import sys\nsys.executable += '-cargo-override'\n",
    );
    let mut child = Command::new(env!("FERROPY_TEST_INTERPRETER"))
        .args(env::args_os().skip(1))
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(source.as_bytes())
        .unwrap();
    process::exit(child.wait().unwrap().code().unwrap_or(1));
}
