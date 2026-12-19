//! Once per game process, before the first effect. Only the worker touches
//! the filesystem. A menu click never waits for the title's save mutex.
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver};

use crate::modules::xgamesave;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Failure {
    NoSave,
    Io,
}

pub(super) type Completion = Receiver<Result<(), Failure>>;

pub(super) fn start(root: PathBuf) -> io::Result<Completion> {
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("story-save-backup".into())
        .spawn(move || {
            let result = match capture(&root) {
                Ok(Some(path)) => {
                    tracing::info!(path = %path.display(), "story: verified pre-effect save backup");
                    Ok(())
                }
                Ok(None) => {
                    tracing::warn!("story: no committed save; save the game before using tools");
                    Err(Failure::NoSave)
                }
                Err(e) => {
                    tracing::warn!(error = %e, "story: save backup failed; no effect applied");
                    Err(Failure::Io)
                }
            };
            let _ = tx.send(result);
        })?;
    Ok(rx)
}

#[cfg(windows)]
fn stamp() -> String {
    let mut t = windows_sys::Win32::Foundation::SYSTEMTIME::default();
    // SAFETY: GetLocalTime fills only the supplied SYSTEMTIME.
    unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t) };
    format!(
        "{:04}{:02}{:02}-{:02}{:02}{:02}-{:03}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds
    )
}

#[cfg(not(windows))]
fn stamp() -> String {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .to_string()
}

fn plain(path: &Path) -> io::Result<fs::Metadata> {
    let m = fs::symlink_metadata(path)?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        if m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(io::Error::other("unexpected reparse point in save path"));
        }
    }
    if !m.is_dir() && !m.is_file() {
        return Err(io::Error::other("unexpected link or device in save path"));
    }
    Ok(m)
}

fn directory(path: &Path) -> io::Result<()> {
    if !plain(path)?.is_dir() {
        return Err(io::Error::other("expected a local directory"));
    }
    Ok(())
}

fn digest(path: &Path) -> io::Result<blake3::Hash> {
    let mut hash = blake3::Hasher::new();
    hash.update_reader(File::open(path)?)?;
    Ok(hash.finalize())
}

type Index = BTreeMap<PathBuf, blake3::Hash>;

// XGameSave owns version commits. Don't run its repair/migration logic on
// the live directory; ignore uncommitted versions and deleted containers.
fn scan(dir: &Path, rel: &Path, files: &mut Index) -> io::Result<()> {
    let parent = dir.join(rel);
    directory(&parent)?;
    for entry in fs::read_dir(&parent)? {
        let entry = entry?;
        let key = rel.join(entry.file_name());
        let path = entry.path();
        let m = plain(&path)?;
        if m.is_dir() {
            if rel.starts_with("saves")
                && matches!(
                    path.extension().and_then(|s| s.to_str()),
                    Some("new" | "gone")
                )
            {
                continue;
            }
            scan(dir, &key, files)?;
        } else {
            files.insert(key, digest(&path)?);
        }
    }
    Ok(())
}

fn index(title: &Path) -> io::Result<Index> {
    let mut files = Index::new();
    for name in ["saves", "storage"] {
        match plain(&title.join(name)) {
            Ok(_) => scan(title, Path::new(name), &mut files)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            Err(e) => return Err(e),
        }
    }
    Ok(files)
}

fn verify_manifests(title: &Path, files: &Index) -> io::Result<bool> {
    let mut ready = false;
    for key in files.keys().filter(|p| p.starts_with("saves")) {
        let Some(dir) = key.parent() else { continue };
        let version = dir
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|name| name.strip_prefix('v'));
        if !version.is_some_and(|n| n.parse::<u64>().is_ok()) {
            continue;
        }
        if !files.contains_key(&dir.join("manifest")) {
            return Err(io::Error::other("save version lacks a manifest"));
        }
        if key.file_name().is_some_and(|n| n == "manifest") {
            let bytes = fs::read(title.join(key))?;
            let names = xgamesave::parse_manifest(&bytes)
                .ok_or_else(|| io::Error::other("invalid save manifest"))?;
            let blobs = names.len() - 2;
            if (0..blobs).any(|i| !files.contains_key(&dir.join(i.to_string()))) {
                return Err(io::Error::other("incomplete save version"));
            }
            ready |= blobs > 0;
        }
    }
    Ok(ready)
}

fn capture(root: &Path) -> io::Result<Option<PathBuf>> {
    static SERIAL: AtomicU64 = AtomicU64::new(0);
    let data = root.join("data");
    let id = format!("{:08X}", super::TITLE);
    let title = data.join(&id);
    for path in [root, &data, &title] {
        directory(path)?;
    }
    // The backup is never under data/, story-data/, or a game directory.
    let backups = root.join("save-backups");
    match fs::create_dir(&backups) {
        Ok(()) => (),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (),
        Err(e) => return Err(e),
    }
    directory(&backups)?;
    let name = format!(
        "{}-{}-{}",
        stamp(),
        std::process::id(),
        SERIAL.fetch_add(1, Ordering::Relaxed)
    );
    let temp = backups.join(format!(".{name}.partial"));
    let complete = backups.join(name);
    if complete.try_exists()? {
        return Err(io::Error::other("backup name already used"));
    }
    // Serialize with container commits, deletes and migration. This lock is
    // never held by the F10 UI or across a call into the SDK.
    let _guard = xgamesave::saves_lock();
    let before = index(&title)?;
    if !verify_manifests(&title, &before)? {
        return Ok(None);
    }
    fs::create_dir(&temp)?;
    let copy = temp.join(id);
    let result = (|| {
        fs::create_dir(&copy)?;
        for folder in ["saves", "storage"] {
            fs::create_dir(copy.join(folder))?;
        }
        for key in before.keys() {
            let from = title.join(key);
            let to = copy.join(key);
            if let Some(parent) = to.parent() {
                fs::create_dir_all(parent)?;
            }
            // Write independent bytes, never link the backup to a live blob.
            let mut out = File::create_new(to)?;
            io::copy(&mut File::open(from)?, &mut out)?;
            out.sync_all()?;
        }
        if index(&copy)? != before || index(&title)? != before {
            return Err(io::Error::other(
                "backup verification failed or save changed",
            ));
        }
        let mut receipt = File::create_new(temp.join("BLAKE3SUMS.txt"))?;
        for (path, hash) in &before {
            writeln!(
                receipt,
                "{hash}  {:08X}/{}",
                super::TITLE,
                path.to_string_lossy().replace('\\', "/")
            )?;
        }
        receipt.sync_all()?;
        drop(receipt);
        fs::rename(&temp, &complete)
    })();
    if result.is_err()
        && temp.canonicalize().ok().as_deref() == Some(temp.as_path())
        && temp.parent() == Some(backups.as_path())
        && temp.starts_with(root)
    {
        // Only the verified staging directory created above, never a live save.
        let _ = fs::remove_dir_all(&temp);
    }
    result?;
    Ok(Some(complete))
}
