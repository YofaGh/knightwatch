use std::{
    fs,
    path::{Component, Path, PathBuf},
};

use crate::UpdateError;

/// File name of the systemd helper that ships next to knightwatch on Linux.
pub const HELPER: &str = "kw-systemd-helper";

/// New files written next to the ones they replace, not yet swapped in.
#[derive(Debug)]
pub struct Staged {
    bin: PathBuf,
    /// (temp file, file it replaces)
    helper: Option<(PathBuf, PathBuf)>,
}

fn io_err(path: &Path) -> impl FnOnce(std::io::Error) -> UpdateError + '_ {
    move |source| UpdateError::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// Refuses installs that `update` must not overwrite.
///
/// # Errors
/// `Homebrew` under a `Cellar` folder; `DevBuild` inside cargo's
/// `target/debug` or `target/release` (also `target/<triple>/…`).
pub fn check_location(exe: &Path, crate_name: &str) -> Result<(), UpdateError> {
    let names: Vec<&str> = exe
        .components()
        .filter_map(|c| match c {
            Component::Normal(name) => name.to_str(),
            _ => None,
        })
        .collect();
    if names.contains(&"Cellar") {
        return Err(UpdateError::Homebrew(crate_name.to_string()));
    }
    let profile = |name: &&str| *name == "debug" || *name == "release";
    let dev = names
        .windows(2)
        .any(|w| matches!(w, [t, p] if *t == "target" && profile(p)))
        || names
            .windows(3)
            .any(|w| matches!(w, [t, _, p] if *t == "target" && profile(p)));
    if dev {
        return Err(UpdateError::DevBuild);
    }
    Ok(())
}

/// Hidden temp file beside `target`, so the final rename stays on one filesystem.
fn temp_path(target: &Path) -> PathBuf {
    let name = target
        .file_name()
        .map_or_else(Default::default, |n| n.to_string_lossy());
    target.with_file_name(format!(".{name}.kw-update"))
}

fn write_executable(path: &Path, data: &[u8]) -> Result<(), UpdateError> {
    fs::write(path, data).map_err(io_err(path))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).map_err(io_err(path))?;
    }
    Ok(())
}

/// Writes every new file before anything is swapped, so a permission problem
/// shows up while the old install is still whole. `helper` is only written
/// when a helper is already installed next to `exe`.
///
/// # Errors
/// `Io` for the first file that couldn't be written; nothing is left behind.
pub fn stage(exe: &Path, bin: &[u8], helper: Option<&[u8]>) -> Result<Staged, UpdateError> {
    let mut staged = Staged {
        bin: temp_path(exe),
        helper: None,
    };
    if let Err(e) = write_executable(&staged.bin, bin) {
        discard(&staged);
        return Err(e);
    }
    let installed = exe.with_file_name(HELPER);
    if let Some(data) = helper.filter(|_| installed.is_file()) {
        let temp = temp_path(&installed);
        if let Err(e) = write_executable(&temp, data) {
            discard(&staged);
            let _ = fs::remove_file(&temp);
            return Err(e);
        }
        staged.helper = Some((temp, installed));
    }
    Ok(staged)
}

/// Removes the staged temp files.
pub fn discard(staged: &Staged) {
    let _ = fs::remove_file(&staged.bin);
    if let Some((temp, _)) = &staged.helper {
        let _ = fs::remove_file(temp);
    }
}

/// Swaps the staged files in: the helper by rename, the running binary with
/// `self_replace` (which also works on Windows, where it is locked).
///
/// # Errors
/// `Io` naming the file that couldn't be replaced; temp files are removed.
pub fn swap(staged: &Staged) -> Result<(), UpdateError> {
    // The binary first: `self_replace` copies the file again and can run out
    // of space, while the helper's rename in the same folder can't.
    let result = (|| {
        let exe = std::env::current_exe().unwrap_or_else(|_| staged.bin.clone());
        self_replace::self_replace(&staged.bin).map_err(io_err(&exe))?;
        if let Some((temp, target)) = &staged.helper {
            fs::rename(temp, target).map_err(io_err(target))?;
        }
        Ok(())
    })();
    discard(staged);
    result
}

#[cfg(test)]
#[path = "install_tests.rs"]
mod tests;
