//! Saves an app's settings to a zip before its leftovers are moved.
use crate::disk;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};

/// Rebuilt by the app, so not worth saving.
const SKIP: [&str; 8] = ["cache", "code cache", "gpucache", "caches", "logs", "temp", "tmp", "crashpad"];

/// Any error means the zip can't be trusted, and the caller must not move the originals.
pub fn zip(paths: &[PathBuf], to: &Path) -> io::Result<usize> {
    fs::create_dir_all(to.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
    let partial = to.with_extension("part");
    let mut w = ZipWriter::new(File::create(&partial)?);
    let mut count = 0;
    for (n, p) in paths.iter().enumerate() {
        // Numbered, because Roaming\\App and Local\\App share a name.
        let name = format!("{} - {}", n + 1, p.file_name().unwrap_or_default().to_string_lossy());
        add(&mut w, p, &name, &mut count)?;
    }
    w.finish()?;
    let saved = ZipArchive::new(File::open(&partial)?)?.len();
    if saved != count {
        return Err(io::Error::other("zip is incomplete"));
    }
    fs::rename(partial, free(to))?;
    Ok(count)
}

fn free(to: &Path) -> PathBuf {
    let stem = to.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    (1..).map(|n| if n == 1 { to.to_path_buf() } else { to.with_file_name(format!("{stem} ({n}).zip")) }).find(|p| !p.exists()).unwrap_or(to.into())
}

fn add(w: &mut ZipWriter<File>, p: &Path, name: &str, count: &mut usize) -> io::Result<()> {
    let md = fs::symlink_metadata(p)?;
    if disk::is_link(&md) {
        return Ok(());
    }
    if md.is_dir() {
        for e in fs::read_dir(p)? {
            let e = e?;
            let n = e.file_name().to_string_lossy().into_owned();
            if !SKIP.contains(&n.to_lowercase().as_str()) {
                add(w, &e.path(), &format!("{name}/{n}"), count)?;
            }
        }
        return Ok(());
    }
    w.start_file(name, SimpleFileOptions::default().large_file(md.len() > u32::MAX as u64))?;
    io::copy(&mut File::open(p)?, w)?;
    *count += 1;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn zips_settings_and_skips_caches() {
        let d = std::env::temp_dir().join(format!("broom-zip-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("App/Cache")).unwrap();
        fs::write(d.join("App/settings.json"), "mine").unwrap();
        fs::write(d.join("App/Cache/junk"), "x").unwrap();
        let to = d.join("out/App.zip");
        assert_eq!(zip(&[d.join("App")], &to).unwrap(), 1);
        let mut text = String::new();
        ZipArchive::new(File::open(&to).unwrap()).unwrap().by_name("1 - App/settings.json").unwrap().read_to_string(&mut text).unwrap();
        assert_eq!(text, "mine");
        zip(&[d.join("App")], &to).unwrap(); // the first zip isn't replaced
        assert_eq!(d.join("out").read_dir().unwrap().count(), 2);
        assert!(zip(&[d.join("missing")], &to).is_err());
        fs::remove_dir_all(d).unwrap();
    }
}
