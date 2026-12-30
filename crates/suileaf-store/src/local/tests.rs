use super::*;
use tempfile::tempdir;
use uuid::Uuid;

#[test]
fn local_access_is_bound_to_the_header_and_cannot_be_replayed_after_revocation() -> Result<()> {
    let root = tempdir()?;
    let dir = root.path().join("fixture");
    let device = dir.join("device");
    let pass = Uuid::new_v4().to_string();
    let (mut vault, _) = Vault::create(&dir, &pass)?;
    let portable = vault.header()?;
    vault.allow_local(&pass)?;
    let token = files::read(&dir)?.unwrap();
    let slot = files::read(&device)?.unwrap();
    for bytes in [&token, &slot] {
        ensure!(!bytes.windows(pass.len()).any(|s| s == pass.as_bytes()));
        ensure!(
            !bytes
                .windows(vault.master.len())
                .any(|s| s == &vault.master[..])
        );
    }
    // An interrupted deletion cannot be undone by restoring stale grant files.
    files::revoke(&dir, &token)?;
    vault.require_password(&pass)?;
    ensure!(files::read(&device)?.is_none());
    files::publish(&dir, &token)?;
    files::publish(&device, &slot)?;
    ensure!(!vault.access_mode()?.auto_open);
    drop(vault);
    ensure!(Vault::open_local(&dir).is_err());
    let unlocked = Vault::open(&dir, &pass)?;
    ensure!(unlocked.header()? == portable);
    Ok(())
}

#[test]
fn missing_authorization_in_an_initial_vault_never_triggers_a_replacement() -> Result<()> {
    let root = tempdir()?;
    let dir = root.path().join("slot");
    let initial = Vault::open_local(&dir)?.context("missing session")?;
    ensure!(initial.header().is_err());
    ensure!(initial.fork()?.header().is_err());
    let token = files::read(&dir)?.unwrap();
    let id = initial.vault_id().to_owned();
    ensure!(Vault::open_local(&dir).is_err());
    drop(initial);
    let header = fs::read(dir.join("vault.key"))?;
    files::revoke(&dir, &token)?;
    ensure!(Vault::open_local(&dir)?.is_none());
    ensure!(header == fs::read(dir.join("vault.key"))?);
    let mut wrong = token.clone();
    wrong[PREFIX] ^= 1;
    files::publish(&dir, &wrong)?;
    ensure!(Vault::open_local(&dir).is_err());
    files::revoke(&dir, &wrong)?;
    files::publish(&dir, &token)?;
    let mut reopened = Vault::open_local(&dir)?.context("missing original")?;
    ensure!(reopened.vault_id() == id);
    let secret = Uuid::new_v4().to_string();
    reopened.enroll_password(&secret)?;
    ensure!(reopened.header().is_ok());
    drop(reopened);
    files::publish(&dir, &token)?;
    ensure!(Vault::open_local(&dir).is_err());
    ensure!(Vault::open(&dir, &secret)?.vault_id() == id);
    Ok(())
}

#[test]
fn parked_vault_retains_both_files_and_is_initially_reopenable() -> Result<()> {
    let root = tempdir()?;
    let dir = root.path().join("vault");
    let initial = Vault::open_local(&dir)?.context("missing session")?;
    let id = initial.vault_id().to_owned();
    let mut extra = Some(initial.fork()?);
    ensure!(Vault::park_empty(&mut extra).is_err());
    ensure!(extra.is_some());
    drop(extra);
    let mut session = Some(initial);
    Vault::park_empty(&mut session)?;
    ensure!(session.is_none());
    ensure!(!dir.exists() && files::read(&dir)?.is_none());
    let parked = fs::read_dir(root.path())?
        .next()
        .context("missing preserved directory")??
        .path()
        .join("vault");
    let entry = Vault::open_local(&parked)?.context("missing preserved vault")?;
    ensure!(entry.vault_id() == id);
    Ok(())
}

#[test]
fn occupied_directory_blocks_creation_without_replacing_markers() -> Result<()> {
    let root = tempdir()?;
    let dir = root.path().join("vault");
    fs::create_dir(&dir)?;
    fs::write(dir.join("marker"), b"unchanged")?;
    ensure!(Vault::open_local(&dir).is_err());
    ensure!(!Vault::exists(&dir));
    ensure!(files::read(&dir)?.is_none());
    ensure!(fs::read(dir.join("marker"))? == b"unchanged");
    Ok(())
}

#[test]
fn failed_move_recovers_only_the_original_vault() -> Result<()> {
    let root = tempdir()?;
    let dir = root.path().join("vault");
    let mut session = Vault::open_local(&dir)?;
    let id = session.as_ref().unwrap().vault_id().to_owned();
    let mut late_target = None;
    let result = Vault::park_with(&mut session, |from, to| {
        fs::create_dir(to)?;
        fs::write(to.join("late"), b"kept")?;
        late_target = Some(to.to_owned());
        files::move_empty(from, to)
    });
    ensure!(result.is_err());
    ensure!(fs::read(late_target.unwrap().join("late"))? == b"kept");
    let original = session.as_ref().context("session was lost")?;
    ensure!(original.vault_id() == id);
    original.verify_local()?;
    let result = Vault::park_with(&mut session, |from, to| {
        files::move_empty(from, to)?;
        bail!("simulated directory flush error")
    });
    ensure!(result.is_err());
    ensure!(session.is_none() && !dir.exists());
    Ok(())
}

#[test]
fn parked_vault_excludes_another_opener_during_the_move() -> Result<()> {
    let root = tempdir()?;
    let dir = root.path().join("空白库");
    let mut session = Vault::open_local(&dir)?;
    Vault::park_with(&mut session, |from, to| {
        ensure!(lock(from).is_err(), "second opener acquired the vault");
        files::move_empty(from, to)
    })?;
    ensure!(session.is_none() && !dir.exists());
    ensure!(Vault::open_local(&dir)?.is_some());
    Ok(())
}

#[cfg(windows)]
#[test]
fn existing_move_marker_is_never_replaced_or_removed() -> Result<()> {
    let root = tempdir()?;
    let dir = root.path().join("vault");
    let mut session = Vault::open_local(&dir)?;
    let marker = crate::move_lock_path(&dir)?;
    fs::write(&marker, b"occupied")?;
    ensure!(Vault::park_empty(&mut session).is_err());
    ensure!(fs::read(marker)? == b"occupied");
    session
        .as_ref()
        .context("missing session")?
        .verify_local()?;
    Ok(())
}
