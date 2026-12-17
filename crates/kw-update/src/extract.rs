use std::{
    io::{Cursor, Read},
    path::Path,
};

use flate2::read::GzDecoder;

use crate::UpdateError;

fn archive_err(e: impl std::fmt::Display) -> UpdateError {
    UpdateError::Archive(format!("cannot read the release archive: {e}"))
}

/// Bytes of the first regular file named `file_name` at any depth, so both the
/// foldered and the flat (headless) release layouts work.
///
/// # Errors
/// `UpdateError::Archive` when the archive can't be read.
pub fn extract_file(
    archive: &[u8],
    is_zip: bool,
    file_name: &str,
) -> Result<Option<Vec<u8>>, UpdateError> {
    let matches = |path: &Path| path.file_name().is_some_and(|n| n == file_name);
    let mut data = vec![];
    if is_zip {
        let mut zip = zip::ZipArchive::new(Cursor::new(archive)).map_err(archive_err)?;
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i).map_err(archive_err)?;
            if entry.is_file() && entry.enclosed_name().is_some_and(|p| matches(&p)) {
                entry.read_to_end(&mut data).map_err(archive_err)?;
                return Ok(Some(data));
            }
        }
    } else {
        let mut tar = tar::Archive::new(GzDecoder::new(archive));
        for entry in tar.entries().map_err(archive_err)? {
            let mut entry = entry.map_err(archive_err)?;
            if entry.header().entry_type().is_file() && matches(&entry.path().map_err(archive_err)?)
            {
                entry.read_to_end(&mut data).map_err(archive_err)?;
                return Ok(Some(data));
            }
        }
    }
    Ok(None)
}

#[cfg(test)]
#[path = "extract_tests.rs"]
mod tests;
