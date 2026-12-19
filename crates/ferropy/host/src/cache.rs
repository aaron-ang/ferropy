//! Cache layout shared by the embedded host and `ferropy clean`.

use std::{
    env,
    path::{self, PathBuf},
};

use etcetera::BaseStrategy as _;

pub(crate) const HASH: usize = 64;
pub(crate) const COMPLETE: &str = ".complete";
/// Older hosts did not hold a lock while running. Never clean their entries.
pub(crate) const MARKER: &[u8] = b"ferropy-1";

/// Resolve the cache directory before the program starts.
///
/// # Errors
///
/// Returns a message if the configured path or user cache cannot be resolved.
pub(crate) fn root() -> Result<PathBuf, String> {
    if let Some(dir) = env::var_os("FERROPY_CACHE_DIR").filter(|dir| !dir.is_empty()) {
        return path::absolute(dir)
            .map_err(|error| format!("cannot resolve FERROPY_CACHE_DIR: {error}"));
    }
    let strategy = etcetera::choose_base_strategy()
        .map_err(|error| format!("cannot find the cache directory: {error}"))?;
    Ok(strategy.cache_dir().join("ferropy"))
}
