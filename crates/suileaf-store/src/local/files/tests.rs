use super::*;
use std::fs;
use tempfile::tempdir;

#[test]
fn device_files_are_scoped_exclusive_and_checked_before_removal() -> Result<()> {
    let tmp = tempdir()?;
    let vault = tmp.path().join("笔记库");
    let device = vault.join("device");
    // 占位路径还没有创建，授权文件与它同级。
    assert!(read(&vault)?.is_none());
    publish(&vault, b"initial")?;
    assert!(!vault.exists());
    fs::create_dir(&vault)?;
    assert!(read(&device)?.is_none());
    let full = vec![42; MAX];
    publish(&device, &full)?;
    let before = fs::read(path(&vault)?)?;
    assert!(publish(&vault, b"replacement").is_err());
    assert!(revoke(&vault, b"different").is_err());
    assert!(fs::read(path(&vault)?)? == before);
    assert!(read(&vault)?.unwrap().as_slice() == b"initial");
    revoke(&vault, b"initial")?;
    assert!(read(&vault)?.is_none());
    assert!(revoke(&vault, b"initial").is_err());
    assert!(read(&device)?.unwrap().as_slice() == full);
    revoke(&device, &full)?;
    Ok(())
}

#[test]
fn rejects_oversized_empty_or_unrelated_entries_without_overwriting() -> Result<()> {
    let tmp = tempdir()?;
    let vault = tmp.path().join("vault");
    let location = path(&vault)?;
    assert!(publish(&vault, &[]).is_err());
    assert!(publish(&vault, &vec![0; MAX + 1]).is_err());
    assert!(publish(&tmp.path().join("../outside"), b"bad").is_err());
    assert!(!location.exists());
    fs::create_dir(&location)?;
    assert!(read(&vault).is_err());
    assert!(publish(&vault, b"replacement").is_err());
    assert!(revoke(&vault, b"fresh").is_err());
    assert!(location.is_dir());

    let other = tmp.path().join("other");
    publish(&other, b"valid")?;
    for bytes in [vec![], vec![42; MAX * 8]] {
        fs::write(path(&other)?, &bytes)?;
        assert!(read(&other).is_err());
        assert!(revoke(&other, b"valid").is_err());
        assert!(fs::read(path(&other)?)? == bytes);
    }
    Ok(())
}

#[test]
fn empty_vault_move_preserves_late_target_and_all_original_files() -> Result<()> {
    let tmp = tempdir()?;
    let dir = tmp.path().join("vault");
    let target = tmp.path().join("saved");
    fs::create_dir(&dir)?;
    fs::write(dir.join("marker"), b"before")?;
    fs::create_dir(&target)?;
    fs::write(target.join("marker"), b"other")?;
    assert!(move_empty(&dir, &target).is_err());
    assert_eq!(fs::read(dir.join("marker"))?, b"before");
    assert_eq!(fs::read(target.join("marker"))?, b"other");
    let new = target.join("empty");
    move_empty(&dir, &new)?;
    assert_eq!(fs::read(new.join("marker"))?, b"before");
    assert!(!dir.exists());
    Ok(())
}

#[cfg(unix)]
#[test]
fn refuses_links_and_permissions_exposing_the_material() -> Result<()> {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let tmp = tempdir()?;
    let vault = tmp.path().join("vault");
    let location = path(&vault)?;
    publish(&vault, b"private")?;
    assert_eq!(location.metadata()?.permissions().mode() & 0o777, 0o600);
    fs::set_permissions(&location, fs::Permissions::from_mode(0o640))?;
    assert!(read(&vault).is_err());
    assert!(revoke(&vault, b"private").is_err());
    fs::set_permissions(&location, fs::Permissions::from_mode(0o600))?;
    let other = tmp.path().join("other");
    fs::hard_link(&location, path(&other)?)?;
    assert!(read(&vault).is_err());
    assert!(revoke(&vault, b"private").is_err());
    fs::remove_file(path(&other)?)?;
    symlink(&location, path(&other)?)?;
    assert!(read(&other).is_err());
    assert!(revoke(&other, b"private").is_err());
    assert!(publish(&other, b"incoming").is_err());
    let alias = tmp.path().join("alias");
    symlink(tmp.path(), &alias)?;
    assert!(read(&alias.join("vault")).is_err());
    assert!(publish(&alias.join("new"), b"new").is_err());
    assert!(move_empty(&alias, &tmp.path().join("unexpected")).is_err());
    assert!(read(&vault)?.unwrap().as_slice() == b"private");
    Ok(())
}

#[test]
fn concurrent_publishers_never_replace_the_winning_record() -> Result<()> {
    use std::sync::Barrier;
    let tmp = tempdir()?;
    let dir = tmp.path().join("vault");
    let ready = Barrier::new(2);
    let try_publish = |value: u8| {
        ready.wait();
        publish(&dir, &[value; MAX]).is_ok()
    };
    let (first, second) = std::thread::scope(|s| {
        let first = s.spawn(|| try_publish(1));
        let second = try_publish(2);
        (first.join().unwrap(), second)
    });
    assert_ne!(first, second);
    let expected = if first { 1 } else { 2 };
    assert!(read(&dir)?.unwrap().as_slice() == [expected; MAX]);
    assert_eq!(fs::read_dir(tmp.path())?.count(), 1);
    Ok(())
}
