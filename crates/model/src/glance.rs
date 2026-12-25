//! **A package looked at without opening it**: its document, for a picture of
//! the song, and its [`preview.opus`](PREVIEW), for a few seconds of how it
//! sounds.
//!
//! Opening an archive unpacks it, audio and all, into a folder that has to
//! outlive the session. A browser showing a folder of fifty projects wants two
//! small entries out of each and nothing on the disk, so this reads them
//! straight out of the zip.
//!
//! # The preview
//!
//! It is optional and is nobody's data: the document does not
//! mention it, opening a project does not look at it, and a package without one
//! — every package older than it, or one saved with previews turned off — is
//! complete. It is written **after** the save it belongs to, because it has to
//! be rendered, so [`write_preview`] changes a package that is already good.
//! An archive is therefore never edited in place: a whole new one is written
//! beside it, its other entries copied as they are without being unpacked, and
//! renamed over the old one only if that is still the file that was read.

use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::document::Document;
use crate::file::{Origin, PackageError};
use crate::package::{classify, doc_path, Kind};

/// The audio preview inside a package, beside `project.json`.
pub const PREVIEW: &str = "preview.opus";
/// What it was in older packages, and still is in one that has been saved since
/// and not been given a new one yet.
const WAV: &str = "preview.wav";

/// What an entry of these bytes is called.
pub(crate) fn name_for(preview: &[u8]) -> &'static str {
    match preview.starts_with(b"RIFF") {
        true => WAV,
        false => PREVIEW,
    }
}

/// Whether this is the name of one, old or new.
pub(crate) fn is_preview(name: &str) -> bool {
    name == PREVIEW || name == WAV
}

/// No preview is longer than this, so nothing bigger is read into memory for
/// one: a file of that name in a package may be anything.
const PREVIEW_MAX: u64 = 32 << 20;

/// What can be seen of a project from outside.
#[derive(Clone, Debug, PartialEq)]
pub struct Glance {
    pub document: Document,
    pub origin: Origin,
    /// Whether there is audio to hear — see [`read_preview`].
    pub has_preview: bool,
}

/// Read a project's document, and whether it has a preview, leaving everything
/// else where it is. Audio paths are as they were stored, not resolved.
pub fn glance(path: &Path) -> Result<Glance, PackageError> {
    let (json, has_preview) = match classify(path) {
        Kind::Folder => (
            std::fs::read_to_string(doc_path(path))?,
            [PREVIEW, WAV].iter().any(|n| path.join(n).is_file()),
        ),
        Kind::Document => (std::fs::read_to_string(path)?, false),
        Kind::Archive => {
            let mut zip = archive(path)?;
            let has = zip.file_names().any(is_preview);
            let mut json = String::new();
            match zip.by_name("project.json") {
                Ok(mut entry) => entry.read_to_string(&mut json)?,
                Err(zip::result::ZipError::FileNotFound) => return Err(PackageError::NotAProject),
                Err(e) => return Err(zip_io(e).into()),
            };
            (json, has)
        }
    };
    let (document, origin) = crate::file::read_json(&json)?;
    Ok(Glance {
        document,
        origin,
        has_preview,
    })
}

/// The bytes of a package's preview, if it has one.
pub fn read_preview(path: &Path) -> io::Result<Option<Vec<u8>>> {
    Ok(match read_as(path, PREVIEW)? {
        Some(bytes) => Some(bytes),
        None => read_as(path, WAV)?,
    })
}

fn read_as(path: &Path, name: &str) -> io::Result<Option<Vec<u8>>> {
    let mut bytes = Vec::new();
    match classify(path) {
        Kind::Document => return Ok(None),
        Kind::Folder => match File::open(path.join(name)) {
            Ok(f) => f.take(PREVIEW_MAX).read_to_end(&mut bytes)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        },
        Kind::Archive => match archive(path)?.by_name(name) {
            Ok(entry) => entry.take(PREVIEW_MAX).read_to_end(&mut bytes)?,
            Err(zip::result::ZipError::FileNotFound) => return Ok(None),
            Err(e) => return Err(zip_io(e)),
        },
    };
    Ok(Some(bytes))
}

/// Put `preview` in the package at `path`, or with `None` take out the one it
/// has. The package is as it was if this fails, if `stop` says to give up, or
/// if somebody saves over it meanwhile.
pub fn write_preview(
    path: &Path,
    preview: Option<&[u8]>,
    stop: &dyn Fn() -> bool,
) -> io::Result<()> {
    match classify(path) {
        Kind::Document => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "only a package can hold a preview",
        )),
        Kind::Folder => {
            let name = preview.map(name_for);
            if let (Some(bytes), Some(name)) = (preview, name) {
                replace(&path.join(name), |f| f.write_all(bytes), || Ok(()))?;
            }
            for other in [PREVIEW, WAV].into_iter().filter(|n| Some(*n) != name) {
                match std::fs::remove_file(path.join(other)) {
                    Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                    _ => {}
                }
            }
            Ok(())
        }
        Kind::Archive => {
            let was = stamp(path)?;
            let mut old = zip::ZipArchive::new(Stopping {
                src: io::BufReader::new(File::open(path)?),
                stop,
            })
            .map_err(zip_io)?;
            if preview.is_none() && !old.file_names().any(is_preview) {
                return Ok(());
            }
            let given_up = || io::Error::new(io::ErrorKind::Interrupted, "given up");
            replace(
                path,
                |file| {
                    let mut new = zip::ZipWriter::new(file);
                    for i in 0..old.len() {
                        if stop() {
                            return Err(given_up());
                        }
                        let entry = old.by_index_raw(i).map_err(zip_io)?;
                        if !is_preview(entry.name()) {
                            new.raw_copy_file(entry).map_err(zip_io)?;
                        }
                    }
                    if let Some(bytes) = preview {
                        new.start_file(name_for(bytes), stored()).map_err(zip_io)?;
                        new.write_all(bytes)?;
                    }
                    new.finish().map_err(zip_io)?;
                    Ok(())
                },
                || match stop() || stamp(path)? != was {
                    true => Err(given_up()),
                    false => Ok(()),
                },
            )
        }
    }
}

/// How a preview is put in an archive: as it is. Audio hardly compresses, and
/// trying would be most of what saving a small project costs.
pub(crate) fn stored() -> zip::write::SimpleFileOptions {
    zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored)
}

/// A file that stops being readable when told to, so that copying a gigabyte
/// of audio can be given up on in the middle of an entry.
struct Stopping<'a> {
    src: io::BufReader<File>,
    stop: &'a dyn Fn() -> bool,
}

impl Read for Stopping<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match (self.stop)() {
            // Not `Interrupted`, which a copy takes as "try again".
            true => Err(io::Error::other("given up")),
            false => self.src.read(buf),
        }
    }
}

impl io::Seek for Stopping<'_> {
    fn seek(&mut self, to: io::SeekFrom) -> io::Result<u64> {
        self.src.seek(to)
    }
}

/// Write a new file beside `path` and rename it into place if `still` agrees
/// at the last moment; otherwise leave nothing behind.
fn replace(
    path: &Path,
    write: impl FnOnce(&mut File) -> io::Result<()>,
    still: impl FnOnce() -> io::Result<()>,
) -> io::Result<()> {
    let tmp: PathBuf = crate::file::temp_sibling(path);
    let done = File::create(&tmp)
        .and_then(|mut f| {
            write(&mut f)?;
            // On the disk before it takes the place of a file that is.
            f.sync_all()
        })
        .and_then(|()| still())
        .and_then(|()| std::fs::rename(&tmp, path));
    if done.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    done
}

/// Enough to tell whether a file is still the one that was read.
fn stamp(path: &Path) -> io::Result<(u64, Option<SystemTime>)> {
    let meta = std::fs::metadata(path)?;
    Ok((meta.len(), meta.modified().ok()))
}

fn archive(path: &Path) -> io::Result<zip::ZipArchive<io::BufReader<File>>> {
    zip::ZipArchive::new(io::BufReader::new(File::open(path)?)).map_err(zip_io)
}

fn zip_io(e: zip::result::ZipError) -> io::Error {
    io::Error::other(e)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::package;
    use crate::prefs::SessionPrefs;
    use crate::track::{TrackCommand, TrackKind};

    fn song() -> Document {
        let mut doc = Document::default();
        doc.apply(crate::Command::from(TrackCommand::Add {
            id: crate::ids::TrackId(1),
            kind: TrackKind::Midi,
            name: "Keys".into(),
        }));
        doc
    }

    fn both(dir: &Path) -> [PathBuf; 2] {
        let (zip, folder) = (dir.join("zip.applause"), dir.join("folder.applause"));
        std::fs::create_dir(&folder).unwrap();
        let prefs = SessionPrefs::default();
        package::save_archive(&song(), &prefs, &zip).unwrap();
        package::save_folder(&song(), &prefs, &folder).unwrap();
        [zip, folder]
    }

    #[test]
    fn a_glance_is_the_document_and_unpacks_nothing() {
        let dir = tempfile::tempdir().unwrap();
        for path in both(dir.path()) {
            let g = glance(&path).unwrap();
            assert_eq!(g.document, song());
            assert!(!g.has_preview);
            assert_eq!(
                read_preview(&path).unwrap(),
                None,
                "and none is not an error"
            );
        }
        std::fs::write(dir.path().join("x.applause"), b"hello").unwrap();
        assert!(glance(&dir.path().join("x.applause")).is_err());
    }

    #[test]
    fn a_preview_goes_in_is_replaced_and_comes_out_and_the_rest_is_untouched() {
        let dir = tempfile::tempdir().unwrap();
        for path in both(dir.path()) {
            let work = || tempfile::tempdir().unwrap();
            let before = package::open(&path, work().path()).unwrap().document;
            for bytes in [&b"first"[..], b"second"] {
                write_preview(&path, Some(bytes), &|| false).unwrap();
                assert_eq!(read_preview(&path).unwrap().as_deref(), Some(bytes));
                assert!(glance(&path).unwrap().has_preview);
                let opened = package::open(&path, work().path()).unwrap();
                assert_eq!(opened.document, before, "it opens as it always did");
            }
            write_preview(&path, None, &|| false).unwrap();
            assert_eq!(read_preview(&path).unwrap(), None);

            // One of the old kind is heard until there is a new one, and then
            // it is gone.
            for bytes in [&b"RIFF, old"[..], b"OggS, new"] {
                write_preview(&path, Some(bytes), &|| false).unwrap();
                assert!(glance(&path).unwrap().has_preview);
                assert_eq!(read_preview(&path).unwrap().as_deref(), Some(bytes));
            }
            write_preview(&path, None, &|| false).unwrap();
            assert!(!glance(&path).unwrap().has_preview);
        }
        let left = std::fs::read_dir(dir.path()).unwrap().count();
        assert_eq!(left, 2, "no temp files are left beside them");
    }

    #[test]
    fn giving_up_or_being_saved_over_leaves_the_package_alone() {
        let dir = tempfile::tempdir().unwrap();
        let [zip, _] = both(dir.path());
        let before = std::fs::read(&zip).unwrap();
        assert!(write_preview(&zip, Some(b"x"), &|| true).is_err());
        assert_eq!(std::fs::read(&zip).unwrap(), before);

        // Saved by somebody else between the read and the rename.
        let saved = std::cell::Cell::new(false);
        let meddle = || {
            if !saved.replace(true) {
                let mut doc = song();
                doc.tracks[0].name = "Renamed, and longer".into();
                package::save_archive(&doc, &SessionPrefs::default(), &zip).unwrap();
            }
            false
        };
        assert!(write_preview(&zip, Some(b"x"), &meddle).is_err());
        let g = glance(&zip).unwrap();
        assert_eq!(g.document.tracks[0].name, "Renamed, and longer");
        assert!(!g.has_preview);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
    }
}
