use std::{fs, os::unix::fs::PermissionsExt as _};

use fs_mistrust::Mistrust;
use tempfile::Builder;

#[test]
fn extraction_staging_is_private_before_writing_archive_members() {
    let parent = Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()
        .unwrap();
    let policy = Mistrust::builder()
        .ignore_environment()
        .trust_no_group_id()
        .build()
        .unwrap();
    let staging = super::create(parent.path(), &policy).unwrap();
    assert_eq!(
        fs::metadata(staging.path()).unwrap().permissions().mode() & 0o777,
        0o700
    );
    policy.check_directory(staging.path()).unwrap();
}

#[test]
fn extraction_staging_rejects_untrusted_writable_ancestors() {
    let parent = Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()
        .unwrap();
    fs::set_permissions(parent.path(), fs::Permissions::from_mode(0o777)).unwrap();
    let policy = Mistrust::builder()
        .ignore_environment()
        .trust_no_group_id()
        .build()
        .unwrap();
    assert!(super::create(parent.path(), &policy).is_err());
}
