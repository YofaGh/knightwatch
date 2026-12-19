use crate::prelude::*;

// numbers each save's temp file, so concurrent saves never share or delete each other's
static SAVES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub trait JsonStore: Sized + Default + serde::Serialize + for<'de> serde::Deserialize<'de> {
    const NAME: &'static str;
    fn path() -> Option<std::path::PathBuf>;

    fn load() -> Result<Self> {
        let path = Self::path();
        let Some(path) = path else {
            return Ok(Self::default());
        };
        if !path.exists() {
            return Ok(Self::default());
        }
        let contents = std::fs::read_to_string(&path)
            .map_err(|e| Error::Config(format!("Failed to read {} file: {e}", Self::NAME)))?;
        serde_json::from_str(&contents)
            .map_err(|e| Error::Config(format!("Failed to parse {} file: {e}", Self::NAME)))
    }

    fn save(&self) -> Result<()> {
        let Some(path) = Self::path() else {
            return Err(Error::Config(format!(
                "Failed to determine path for {} file",
                Self::NAME
            )));
        };
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)
                .map_err(|e| Error::Config(format!("Failed to create directory: {e}")))?;
        }
        let contents = serde_json::to_string_pretty(self)
            .map_err(|e| Error::Config(format!("Failed to serialize {}: {e}", Self::NAME)))?;
        write_atomically(&path, contents.as_bytes(), true)
            .map_err(|e| Error::Config(format!("Failed to write {} file: {e}", Self::NAME)))
    }
}

/// Writes a temp file next to `path`, then renames it into place, so a crash
/// never leaves a half-written file. `private` makes it owner-only on unix.
pub fn write_atomically(
    path: &std::path::Path,
    contents: &[u8],
    private: bool,
) -> std::io::Result<()> {
    let n = SAVES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let mut tmp = path.to_path_buf().into_os_string();
    tmp.push(format!(".{}.{n}.tmp", std::process::id()));
    let tmp = std::path::PathBuf::from(tmp);
    let _ = std::fs::remove_file(&tmp); // a stale one would keep its old mode
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    if private {
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    }
    #[cfg(not(unix))]
    let _ = private;
    let mut file = options.open(&tmp)?;
    let written = std::io::Write::write_all(&mut file, contents)
        .and_then(|()| file.sync_all())
        .and_then(|()| std::fs::rename(&tmp, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written
}
