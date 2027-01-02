use std::{
    fs, io,
    path::{Component, Path, PathBuf},
};

pub(crate) const PROGRAM: &str = "program";
/// The directory with one numbered directory for each other entry of `sys.path`.
pub(crate) const SITES: &str = "site";
pub(crate) const LOCATION: &str = ".ferropy-program";

pub(crate) fn program(dir: &Path) -> io::Result<PathBuf> {
    let location = match fs::read_to_string(dir.join(LOCATION)) {
        Ok(location) => location,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(dir.join(PROGRAM)),
        Err(error) => return Err(error),
    };
    let path = Path::new(&location);
    if location.contains('\0')
        || cfg!(windows) && location.contains(['\\', ':'])
        || !location.starts_with(&format!("{PROGRAM}/"))
        || !path
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid program directory",
        ));
    }
    Ok(dir.join(path))
}
