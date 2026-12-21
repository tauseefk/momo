#![cfg(target_os = "macos")]

use std::{fs, os::unix::fs::symlink, path::Path, process::Command};

#[test]
fn installing_through_the_link_is_safe_to_repeat() -> std::io::Result<()> {
    let home = tempfile::tempdir()?;
    let exe = Path::new(env!("CARGO_BIN_EXE_momo"));
    let link = home.path().join(".local/bin/momo");
    let install = |path: &Path| {
        Command::new(path)
            .env("HOME", home.path())
            .arg("install-cli")
            .output()
    };

    assert!(install(exe)?.status.success());
    assert_eq!(fs::read_link(&link)?, exe.canonicalize()?);
    assert!(install(&link)?.status.success());

    fs::remove_file(&link)?;
    assert!(install(exe)?.status.success());
    assert_eq!(fs::read_link(&link)?, exe.canonicalize()?);

    fs::remove_file(&link)?;
    let other = home.path().join("another-command");
    symlink(&other, &link)?;
    assert!(!install(exe)?.status.success());
    assert_eq!(fs::read_link(&link)?, other);

    fs::remove_file(&link)?;
    fs::write(&link, "keep")?;
    assert!(!install(exe)?.status.success());
    assert_eq!(fs::read_to_string(link)?, "keep");
    Ok(())
}
