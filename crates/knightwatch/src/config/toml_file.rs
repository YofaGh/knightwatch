use std::{io::ErrorKind, path::Path};

use super::store::write_atomically;
use crate::prelude::*;

/// Sets the top-level `update_check` in `config.toml`, keeping comments,
/// order and every other key. A missing file is created with just that key;
/// on any error the file is left as it was.
pub fn set_update_check(path: &Path, value: bool) -> Result<()> {
    // write the real file, so a symlinked config.toml (dotfile managers) stays a
    // link; errors still name the path the user gave
    let real = std::fs::canonicalize(path);
    let target = real.as_deref().unwrap_or(path);
    let text = match std::fs::read_to_string(target) {
        Ok(text) => text,
        Err(e) if e.kind() == ErrorKind::NotFound => String::new(),
        Err(e) => return Err(Error::Config(format!("{}: {e}", path.display()))),
    };
    let mut doc: toml_edit::DocumentMut = text
        .parse()
        .map_err(|e| Error::Config(format!("{}: {e}", path.display())))?;
    doc.insert("update_check", toml_edit::value(value));
    let write = || {
        if let Some(dir) = target.parent() {
            std::fs::create_dir_all(dir)?;
        }
        write_atomically(target, doc.to_string().as_bytes(), false)
    };
    write().map_err(|e| match e.kind() {
        // a read-only mount (e.g. a Docker volume) shows up as busy or read-only
        ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem | ErrorKind::ResourceBusy => {
            Error::Config(format!(
                "{} is read-only; edit it by hand ({e})",
                path.display()
            ))
        }
        _ => Error::Config(format!("{}: {e}", path.display())),
    })
}
