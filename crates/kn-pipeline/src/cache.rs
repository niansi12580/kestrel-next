use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::Converter;

/// Identifies one conversion result.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CacheKey(blake3::Hash);

impl CacheKey {
    pub fn new(converter: &dyn Converter, input: &[u8]) -> Self {
        let mut h = blake3::Hasher::new();
        h.update(converter.id().as_bytes());
        h.update(&[0]);
        h.update(&converter.version().to_le_bytes());
        h.update(input);
        CacheKey(h.finalize())
    }

    pub fn to_hex(&self) -> String {
        self.0.to_hex().to_string()
    }
}

/// Content-addressed store under the user's cache directory.
#[derive(Debug, Clone)]
pub struct Cache {
    root: PathBuf,
}

impl Cache {
    /// Opens (creating) a cache at `root`. Refuses locations inside the repo.
    pub fn open(root: impl Into<PathBuf>) -> Result<Self> {
        let root = root.into();
        kn_core::ensure_outside_repo(&root)?;
        std::fs::create_dir_all(&root).with_context(|| format!("creating {}", root.display()))?;
        Ok(Cache { root })
    }

    pub fn path_for(&self, key: &CacheKey) -> PathBuf {
        let hex = key.to_hex();
        self.root.join(&hex[..2]).join(&hex[2..])
    }

    /// Returns the cached output for `input`, converting it first if needed.
    pub fn get_or_convert(&self, converter: &dyn Converter, input: &[u8]) -> Result<PathBuf> {
        let looking = kn_tracy::zone!("cache: look up");
        let key = CacheKey::new(converter, input);
        let path = self.path_for(&key);
        let found = path.is_file();
        drop(looking);
        if found {
            tracing::trace!(converter = converter.id(), key = %key.to_hex(), "cache: hit");
            return Ok(path);
        }
        let output = converter
            .convert(input)
            .with_context(|| format!("converter {} v{}", converter.id(), converter.version()))?;
        let _zone = kn_tracy::zone!("cache: write");
        let dir = path.parent().expect("hashed path has a parent");
        std::fs::create_dir_all(dir)?;
        // Write-then-rename so readers never see partial output.
        let tmp = tempfile_in(dir);
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)?;
        let written = file.write_all(&output);
        drop(file);
        let published = written.and_then(|()| std::fs::rename(&tmp, &path));
        if published.is_err() {
            let _ = std::fs::remove_file(&tmp);
            // A concurrent process may have published the same key while we
            // converted. If the destination now exists, treat it as a hit.
            if path.is_file() {
                return Ok(path);
            }
        }
        published?;
        Ok(path)
    }
}

fn tempfile_in(dir: &Path) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    dir.join(format!(".tmp-{}-{n}", std::process::id()))
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;

    struct TestDir(Cache, PathBuf);

    impl TestDir {
        fn new() -> Self {
            use std::sync::atomic::{AtomicU64, Ordering};
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!("kn-cache-test-{}-{n}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            let cache = Cache::open(&path).expect("temp dir outside repo opens");
            Self(cache, path)
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.1);
        }
    }

    struct TestConverter<F>(F);

    impl<F> Converter for TestConverter<F>
    where
        F: Fn(&[u8]) -> Result<Vec<u8>> + Send + Sync,
    {
        fn id(&self) -> &'static str {
            "test.cache"
        }
        fn version(&self) -> u32 {
            1
        }
        fn convert(&self, input: &[u8]) -> Result<Vec<u8>> {
            (self.0)(input)
        }
    }

    struct KeyHelper;

    impl Converter for KeyHelper {
        fn id(&self) -> &'static str {
            "test.cache"
        }
        fn version(&self) -> u32 {
            1
        }
        fn convert(&self, _input: &[u8]) -> Result<Vec<u8>> {
            unreachable!("KeyHelper only computes cache keys")
        }
    }

    #[test]
    fn concurrent_publisher_final_file_is_accepted() {
        let dir = TestDir::new();
        let cache = &dir.0;
        let published = b"published-by-concurrent-process".to_vec();
        let published_for_closure = published.clone();
        // Stands in for a concurrent process that published the same key and
        // still holds the file open without sharing, so our rename cannot
        // replace it and fails even though the destination exists.
        let holder: Arc<Mutex<Option<std::fs::File>>> = Arc::new(Mutex::new(None));
        #[cfg(windows)]
        let holder_for_closure = Arc::clone(&holder);
        let converter = TestConverter(move |input: &[u8]| {
            let key = CacheKey::new(&KeyHelper, input);
            let dest = cache.path_for(&key);
            std::fs::create_dir_all(dest.parent().expect("hashed path has a parent")).unwrap();
            std::fs::write(&dest, &published_for_closure).unwrap();
            // Compile-time gate: `std::os::windows` does not exist on other
            // targets, so a runtime `cfg!(windows)` would not compile there.
            #[cfg(windows)]
            {
                use std::os::windows::fs::OpenOptionsExt;
                let file = std::fs::OpenOptions::new()
                    .write(true)
                    .share_mode(0)
                    .open(&dest)
                    .unwrap();
                *holder_for_closure.lock().unwrap() = Some(file);
            }
            Ok(published_for_closure.clone())
        });
        let path = cache.get_or_convert(&converter, b"race").unwrap();
        drop(holder.lock().unwrap().take());
        assert_eq!(std::fs::read(&path).unwrap(), published);
    }
}
