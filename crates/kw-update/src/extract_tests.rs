#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::io::Write;

use flate2::{Compression, write::GzEncoder};
use zip::write::SimpleFileOptions;

use super::*;

fn tar_gz(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut builder = tar::Builder::new(GzEncoder::new(vec![], Compression::default()));
    for (path, data) in entries {
        let mut header = tar::Header::new_gnu();
        header.set_size(u64::try_from(data.len()).unwrap());
        header.set_mode(0o755);
        header.set_cksum();
        builder.append_data(&mut header, path, *data).unwrap();
    }
    builder.into_inner().unwrap().finish().unwrap()
}

fn zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(vec![]));
    for (path, data) in entries {
        writer
            .start_file(*path, SimpleFileOptions::default())
            .unwrap();
        writer.write_all(data).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

#[test]
fn finds_binary_in_foldered_tar_gz() {
    let archive = tar_gz(&[
        ("kwtui-x86_64-unknown-linux-gnu/README.md", b"readme"),
        ("kwtui-x86_64-unknown-linux-gnu/kwtui", b"bin"),
    ]);
    assert_eq!(
        extract_file(&archive, false, "kwtui").unwrap(),
        Some(b"bin".to_vec())
    );
}

#[test]
fn finds_binary_in_flat_headless_tar_gz() {
    let archive = tar_gz(&[
        ("knightwatch-headless", b"server"),
        ("kw-systemd-helper", b"helper"),
    ]);
    assert_eq!(
        extract_file(&archive, false, "knightwatch-headless").unwrap(),
        Some(b"server".to_vec())
    );
    assert_eq!(
        extract_file(&archive, false, "kw-systemd-helper").unwrap(),
        Some(b"helper".to_vec())
    );
}

#[test]
fn name_must_match_the_whole_file_name() {
    // `knightwatch` must not match `knightwatch-headless`.
    let archive = tar_gz(&[("knightwatch-headless", b"server")]);
    assert_eq!(extract_file(&archive, false, "knightwatch").unwrap(), None);
}

#[test]
fn finds_exe_in_zip() {
    let archive = zip(&[
        ("kwctl-x86_64-pc-windows-msvc/LICENSE", b"license"),
        ("kwctl-x86_64-pc-windows-msvc/kwctl.exe", b"exe"),
    ]);
    assert_eq!(
        extract_file(&archive, true, "kwctl.exe").unwrap(),
        Some(b"exe".to_vec())
    );
}

#[test]
fn missing_file_is_none_and_corrupt_archive_is_err() {
    let archive = tar_gz(&[("README.md", b"readme")]);
    assert_eq!(extract_file(&archive, false, "kwtui").unwrap(), None);
    assert!(matches!(
        extract_file(b"junk", false, "kwtui"),
        Err(UpdateError::Archive(_))
    ));
    assert!(matches!(
        extract_file(b"junk", true, "kwtui"),
        Err(UpdateError::Archive(_))
    ));
}
