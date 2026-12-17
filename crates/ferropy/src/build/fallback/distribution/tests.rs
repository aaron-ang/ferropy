use std::{
    env,
    ffi::OsString,
    fs,
    io::{self, BufRead as _, BufReader, Write as _},
    net::TcpListener,
    thread,
    time::Duration,
};

use ureq::{Agent, Timeout};

#[test]
fn stalled_download_times_out_and_discards_partial_archive() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let url = format!("http://{}/python.tar.zst", listener.local_addr().unwrap());
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        for line in BufReader::new(&stream).lines() {
            if line.unwrap().is_empty() {
                break;
            }
        }
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\na")
            .unwrap();
        // The join handle holds the connection open without sending the last byte.
        stream
    });
    let dir = tempfile::tempdir().unwrap();
    let agent = Agent::config_builder()
        .proxy(None)
        // Bound the test even if the per-read timeout regresses.
        .timeout_global(Some(Duration::from_secs(5)))
        .build()
        .new_agent();
    let error = super::download_attempt(&agent, &url, dir.path(), Duration::from_secs(1))
        .unwrap_err()
        .downcast::<io::Error>()
        .unwrap();
    drop(server.join().unwrap());
    let error = ureq::Error::from(error);
    assert!(
        matches!(error, ureq::Error::Timeout(Timeout::PerRead)),
        "{error:?}"
    );
    assert!(fs::read_dir(dir.path()).unwrap().next().is_none());
}

#[test]
fn deletes_an_archive_with_another_hash() {
    let dir = tempfile::tempdir().unwrap();
    let archive = dir.path().join("python.tar.zst");
    fs::write(&archive, "damaged").unwrap();
    let error = super::verify(&archive, "0").unwrap_err().to_string();
    assert!(error.ends_with("; it was deleted"), "{error}");
    assert!(!archive.exists());
}

#[test]
fn caches_builds_in_ferropy_cache_dir() {
    let cache = super::cache_dir(Some(OsString::from("cache"))).unwrap();
    assert_eq!(
        cache,
        env::current_dir().unwrap().join("cache").join("python")
    );
}

#[test]
fn caches_builds_in_the_user_cache_without_ferropy_cache_dir() {
    let unset = super::cache_dir(None).unwrap();
    assert!(unset.ends_with("ferropy/python"), "{}", unset.display());
    assert_eq!(super::cache_dir(Some(OsString::new())).unwrap(), unset);
}
