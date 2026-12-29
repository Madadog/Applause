//! **The `.applause` package** — a project as a portable thing on disk.
//!
//! A project is not one file. It is a document plus the audio it references,
//! and the only way to make that portable is to keep the audio *with* it:
//!
//! ```text
//! Song.applause/          a folder … or the same tree zipped into one file
//!   project.json          the document (see crate::file)
//!   audio/                every WAV the document references
//!     rec0001.wav
//!     vox.wav
//!   prefs.json            the session preferences saved with it
//!   preview.opus          optional: a few seconds of how it sounds, for a
//!                         browser — see crate::glance
//! ```
//!
//! Paths are stored **relative to the package** and resolved to absolute at the
//! open boundary, so the document in memory always holds real paths an audio
//! loader can open, and the document on disk always holds paths that survive the
//! folder being moved, copied or emailed.
//!
//! # The part that can destroy a recording
//!
//! [`AudioRelocator`] copies referenced files into `audio/`, and every one of
//! its rules exists because breaking it loses audio that cannot be re-recorded:
//!
//! * A source **already inside** the package is left in place. `std::fs::copy`
//!   of a file onto itself truncates it — that is a take, gone.
//! * Names are **reserved before any copy runs** (the two-pass save). Otherwise
//!   an imported `vox.wav` copied in before the in-folder `vox.wav` is visited
//!   overwrites a file a live clip still points at, and whether it happens
//!   depends on clip order.
//! * The same source asked twice yields **one** copy, and two different sources
//!   sharing a basename get **distinct** destinations.

use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::clip::AudioSource;
use crate::document::Document;
use crate::file::{Origin, PackageError};
use crate::prefs::SessionPrefs;

/// The preferences file inside a package, beside `project.json`.
const PREFS: &str = "prefs.json";

/// The document file inside a package.
pub fn doc_path(folder: &Path) -> PathBuf {
    folder.join("project.json")
}

/// The audio subdirectory inside a package.
pub fn audio_subdir(folder: &Path) -> PathBuf {
    folder.join("audio")
}

/// What kind of thing a path names.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// An uncompressed `Song.applause/` directory.
    Folder,
    /// A single-file `.applause` zip archive.
    Archive,
    /// A bare document — a `project.json`, or anything that isn't the other two
    /// (including a path that doesn't exist, which the open then reports as I/O).
    Document,
}

/// Classify `path` so a caller knows which open verb it needs.
pub fn classify(path: &Path) -> Kind {
    if path.is_dir() {
        Kind::Folder
    } else if is_archive(path) {
        Kind::Archive
    } else {
        Kind::Document
    }
}

/// Resolve the `(package_folder, document)` pair from the path a user picked:
/// a folder → its `project.json`; a file → the file, with its parent as the
/// folder so relative audio still resolves.
pub fn locate_doc(path: &Path) -> (PathBuf, PathBuf) {
    if path.is_dir() {
        (path.to_path_buf(), doc_path(path))
    } else {
        let folder = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        (folder, path.to_path_buf())
    }
}

/// Resolve a stored audio path against the package folder:
///
/// * **absolute** → verbatim (a deliberate reference to material outside);
/// * **relative under `audio/`** → the portable in-package case, joined onto
///   the folder;
/// * **any other relative path** → a 1.0 legacy path (`applause-recordings/…`
///   was relative to the *process CWD*, not the document), absolutized against
///   the CWD to match what 1.0 did. Re-rooting one under the package folder
///   would point at nothing and lose the take.
pub fn resolve_audio(folder: &Path, stored: &Path) -> PathBuf {
    if stored.is_absolute() {
        stored.to_path_buf()
    } else if stored.starts_with("audio") {
        folder.join(stored)
    } else {
        absolutize(stored)
    }
}

/// Make `p` absolute by joining the CWD if needed — unlike `canonicalize`, this
/// does not require the path to exist.
pub fn absolutize(p: &Path) -> PathBuf {
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|c| c.join(p))
            .unwrap_or_else(|_| p.to_path_buf())
    }
}

/// The file name of `p` if it sits **directly** in `dir`.
///
/// "Directly" is the strict reading on purpose: a hand-made package with
/// `audio/stems/vox.wav` in it would, under a looser `starts_with` + `file_name`
/// test, be rewritten to `audio/vox.wav` — a path with no file at the end of it,
/// and one that collides with every other `vox.wav` in a subdirectory. Falling
/// through to the ordinary copy-in path handles it correctly instead.
fn direct_child(dir: &Path, p: &Path) -> Option<String> {
    let rel = p.strip_prefix(dir).ok()?;
    let mut components = rel.components();
    let name = components.next()?;
    components
        .next()
        .is_none()
        .then(|| name.as_os_str().to_string_lossy().into_owned())
}

/// Split a filename into `(stem, extension)`; a name with no extension gets an
/// empty one. Used to disambiguate basename collisions (`rec.wav` → `rec-2.wav`).
fn split_name(name: &str) -> (String, String) {
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => (stem.to_string(), ext.to_string()),
        _ => (name.to_string(), String::new()),
    }
}

/// Copies a project's referenced audio into its `audio/` directory, handing back
/// the package-relative path to store in the document.
///
/// Stateful across a single save: that is what lets it dedup repeated sources
/// and keep two same-named ones apart. See the module note for why each rule is
/// load-bearing.
pub struct AudioRelocator {
    audio_dir: PathBuf,
    /// canonical source → the `audio/<name>` already assigned to it.
    by_src: HashMap<PathBuf, PathBuf>,
    /// destination basenames taken this save.
    used_names: HashSet<String>,
    dir_ready: bool,
    /// Whether the folder is only to be read once and thrown away, and a link to
    /// a sound does as well as a copy.
    borrow: bool,
}

/// `at` as another name for `file`, where there is such a thing.
fn borrowed(file: &Path, at: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    return std::os::unix::fs::symlink(file, at);
    #[cfg(not(unix))]
    return std::fs::copy(file, at).map(|_| ());
}

impl AudioRelocator {
    /// Relocate into `audio_dir`. The directory is created lazily, on the first
    /// real copy, so a save with nothing to copy leaves nothing behind.
    pub fn new(audio_dir: &Path) -> Self {
        Self {
            audio_dir: absolutize(audio_dir),
            by_src: HashMap::new(),
            used_names: HashSet::new(),
            dir_ready: false,
            borrow: false,
        }
    }

    /// Pass one of a save: if `src` already lives inside this package's audio
    /// directory, **reserve its basename** before any copy runs, so a later
    /// [`relocate`](Self::relocate) of a different external source sharing that
    /// name is forced to a fresh one instead of overwriting a file a live clip
    /// still points at. A no-op for external sources. Idempotent.
    pub fn reserve_in_place(&mut self, src: &Path) {
        if let Some(name) = self.in_place_name(src) {
            self.used_names.insert(name);
        }
    }

    /// Pass two: copy `src` into the audio directory and return the
    /// package-relative `audio/<name>` to store.
    ///
    /// `None` means the source is outside the package and could not be read —
    /// missing, or a permissions failure. The caller keeps the original path: a
    /// save must not abort over one stray clip, and a path that still points
    /// somewhere is worth more than a path that points nowhere.
    pub fn relocate(&mut self, src: &Path) -> Option<PathBuf> {
        // Already inside the package: store it relative and copy nothing. Note
        // this branch does **not** require the file to exist — see
        // [`in_place_name`](Self::in_place_name).
        if let Some(name) = self.in_place_name(src) {
            self.used_names.insert(name.clone());
            return Some(PathBuf::from("audio").join(name));
        }
        // External. Canonicalize to a real existing path, which also resolves
        // symlinks and CWD-relative legacy recordings; a missing source is an
        // `Err` and drops out here.
        let canon = std::fs::canonicalize(src).ok()?;
        if let Some(rel) = self.by_src.get(&canon) {
            return Some(rel.clone());
        }
        // Copy in under a name nothing else is using.
        let name = self.unique_name(&canon);
        if !self.dir_ready {
            std::fs::create_dir_all(&self.audio_dir).ok()?;
            self.dir_ready = true;
        }
        let to = self.audio_dir.join(&name);
        // There already, it is the same (see `unique_name`). Otherwise in one
        // step, so that a disk that fills up leaves no half of a file.
        if !to.exists() {
            let tmp = crate::file::temp_sibling(&to);
            let copied = match self.borrow {
                true => borrowed(&canon, &tmp).and_then(|()| std::fs::rename(&tmp, &to)),
                false => std::fs::copy(&canon, &tmp).and_then(|_| crate::file::settle(&tmp, &to)),
            };
            if copied.is_err() {
                let _ = std::fs::remove_file(&tmp);
                return None;
            }
        }
        let rel = PathBuf::from("audio").join(&name);
        self.used_names.insert(name);
        self.by_src.insert(canon, rel.clone());
        Some(rel)
    }

    /// The basename `src` has *inside* this package's audio directory, if it is
    /// directly in there. The one place "is this file already ours?" is decided,
    /// so [`reserve_in_place`](Self::reserve_in_place) and
    /// [`relocate`](Self::relocate) cannot disagree about it.
    ///
    /// **Lexical first, and deliberately not conditional on the file existing.**
    /// A save has to relativize an in-package path whether or not the audio is
    /// there right now — a drive not plugged in, a project restored without its
    /// audio. Requiring existence meant that opening such a project (which roots
    /// every relative path against the folder) and saving it wrote the absolute
    /// path back, so each open/save cycle baked this machine's directory deeper
    /// into a file whose whole purpose is to be portable.
    ///
    /// The resolved check that follows is not redundant: it is what recognises a
    /// symlink pointing into the package from outside it.
    fn in_place_name(&self, src: &Path) -> Option<String> {
        direct_child(&self.audio_dir, src).or_else(|| {
            let canon = std::fs::canonicalize(src).ok()?;
            direct_child(&std::fs::canonicalize(&self.audio_dir).ok()?, &canon)
        })
    }

    /// A destination basename not yet used this save (suffixing `-2`, `-3`, …),
    /// nor by another file that is in the folder: no clip has that one now, but
    /// an undo may bring one back that does.
    fn unique_name(&self, canon: &Path) -> String {
        let raw = canon
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "audio.wav".to_string());
        let free = |name: &str| {
            let there = self.audio_dir.join(name);
            !self.used_names.contains(name) && (!there.exists() || same_bytes(canon, &there))
        };
        if free(&raw) {
            return raw;
        }
        let (stem, ext) = split_name(&raw);
        for n in 2u32.. {
            let cand = if ext.is_empty() {
                format!("{stem}-{n}")
            } else {
                format!("{stem}-{n}.{ext}")
            };
            if free(&cand) {
                return cand;
            }
        }
        raw // unreachable: the loop only ends by returning
    }
}

/// Whether two files hold the same. Not if either cannot be read.
fn same_bytes(a: &Path, b: &Path) -> bool {
    let same = || -> std::io::Result<bool> {
        let (a, b) = (std::fs::File::open(a)?, std::fs::File::open(b)?);
        if a.metadata()?.len() != b.metadata()?.len() {
            return Ok(false);
        }
        let mut left = a.metadata()?.len();
        let (mut a, mut b) = (a, b);
        let (mut x, mut y) = (vec![0u8; 1 << 16], vec![0u8; 1 << 16]);
        while left > 0 {
            let n = left.min(x.len() as u64) as usize;
            a.read_exact(&mut x[..n])?;
            b.read_exact(&mut y[..n])?;
            if x[..n] != y[..n] {
                return Ok(false);
            }
            left -= n as u64;
        }
        Ok(true)
    };
    same().unwrap_or(false)
}

// --- opening and saving a whole package ------------------------------------

/// A project, opened.
#[derive(Clone, Debug, PartialEq)]
pub struct Opened {
    pub document: Document,
    /// The folder the document's audio was resolved against. For an archive
    /// this is the extraction directory, and it **must outlive the session** —
    /// the document's audio paths point into it.
    pub folder: PathBuf,
    /// Which generation wrote the file. [`Origin::Imported`] means saving
    /// should write a package *elsewhere* rather than over the original.
    pub origin: Origin,
    /// The session preferences saved beside the document, or the defaults for
    /// a project that has none (an older one, or a 1.0 one).
    pub prefs: SessionPrefs,
}

/// What a save could not put in the package.
///
/// Empty is the normal case. A non-empty report is not an error — the save
/// succeeded — but it is the one thing a caller should surface, because "this
/// project opens on another machine" is exactly what stops being true of it.
///
/// A [`File`](AudioSource::File) entry carries the **resolved** path, the place
/// the save actually looked, which is what a user needs to see. A
/// [`Take`](AudioSource::Take) entry means a session recording reached the save
/// without having been bound to a file first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SaveReport {
    pub unpackaged: Vec<AudioSource>,
    /// What each file the document named is called in the package.
    pub packed: Vec<(PathBuf, PathBuf)>,
}

impl SaveReport {
    pub fn is_complete(&self) -> bool {
        self.unpackaged.is_empty()
    }
}

/// Every audio source in the document, including the stashed comp takes and
/// the layers of every loop.
///
/// The takes matter: an alternate take is audio the user recorded and can still
/// select, so a save that packaged only the active ones would quietly make the
/// comp un-restorable on another machine.
fn audio_sources_mut(doc: &mut Document) -> impl Iterator<Item = &mut AudioSource> {
    doc.strips_mut().flat_map(|t| t.audio_sources_mut())
}

/// Open an uncompressed package folder (or a bare `project.json`), resolving its
/// audio to absolute paths.
///
/// Accepts a 1.0 file too — [`Opened::origin`] says which it was.
pub fn open_folder(path: &Path) -> Result<Opened, PackageError> {
    let (folder, doc) = locate_doc(path);
    let (mut document, origin) = crate::file::read(&doc)?;
    for source in audio_sources_mut(&mut document) {
        if let AudioSource::File(p) = source {
            let resolved = resolve_audio(&folder, p);
            if resolved != *p {
                *source = AudioSource::File(resolved);
            }
        }
    }
    let prefs = read_prefs(&folder);
    Ok(Opened {
        document,
        folder,
        origin,
        prefs,
    })
}

/// Open a compressed `.applause` archive by extracting it into `work_dir`.
///
/// `work_dir` must persist for as long as the project is open: the returned
/// document's audio paths point into it, and a re-save reads them back.
pub fn open_archive(zip: &Path, work_dir: &Path) -> Result<Opened, PackageError> {
    unzip_to(zip, work_dir)?;
    open_folder(work_dir)
}

/// Open whatever `path` is. `work_dir` is used **only** if it turns out to be
/// an archive; for a folder or a bare document it is ignored.
pub fn open(path: &Path, work_dir: &Path) -> Result<Opened, PackageError> {
    match classify(path) {
        Kind::Archive => open_archive(path, work_dir),
        Kind::Folder | Kind::Document => open_folder(path),
    }
}

/// Save `document` as an uncompressed package folder.
///
/// The document is **not** modified: relocation happens on a clone, so the
/// caller's in-memory paths still point where they did and a subsequent save
/// behaves the same as this one.
pub fn save_folder(
    document: &Document,
    prefs: &SessionPrefs,
    folder: &Path,
) -> Result<SaveReport, PackageError> {
    save_into(document, prefs, folder, false)
}

/// [`save_folder`], with links to the sounds if they need only be `borrow`ed.
fn save_into(
    document: &Document,
    prefs: &SessionPrefs,
    folder: &Path,
    borrow: bool,
) -> Result<SaveReport, PackageError> {
    let mut doc = document.clone();
    let mut report = SaveReport::default();
    let mut reloc = AudioRelocator::new(&audio_subdir(folder));
    reloc.borrow = borrow;

    // Pass 1: reserve the names of files already inside the package, before any
    // copy can take one of them. Order-independent by construction.
    //
    // Each stored path is resolved against *this* folder on the way in, because
    // a document that was hand-written — or opened and never edited — can hold
    // package-relative paths, and `canonicalize` would resolve those against the
    // process CWD instead. The resolution is an input to the relocator only: it
    // is never written back, so a source that cannot be packaged keeps exactly
    // the path the document had rather than acquiring a machine-specific one.
    for source in audio_sources_mut(&mut doc) {
        if let AudioSource::File(p) = source {
            reloc.reserve_in_place(&resolve_audio(folder, p));
        }
    }
    // Pass 2: copy in, rewriting each source to its package-relative path.
    for source in audio_sources_mut(&mut doc) {
        let stored = match source {
            AudioSource::File(p) => p.clone(),
            // A session take has no file yet. Resolving one to its recording is
            // the session's job (it owns the scratch area); by the time a
            // document reaches here it should hold files.
            take @ AudioSource::Take(_) => {
                report.unpackaged.push(take.clone());
                continue;
            }
        };
        let resolved = resolve_audio(folder, &stored);
        // Existence is checked separately from relocation, because the two
        // answer different questions. Relocation asks "what path should the
        // document store?" — and for something already in the package that is
        // `audio/<name>` whether the file is there or not. The report asks "is
        // this package complete?", which is what a caller shows a user, so it
        // carries the *resolved* path: the place we actually looked.
        let there = resolved.exists();
        let rel = reloc.relocate(&resolved);
        if !there || rel.is_none() {
            report.unpackaged.push(AudioSource::File(resolved));
        }
        if let Some(rel) = rel {
            report.packed.push((stored, rel.clone()));
            *source = AudioSource::File(rel);
        }
    }

    crate::file::write(&doc, doc_path(folder))?;
    write_prefs(prefs, folder)?;
    Ok(report)
}

/// Where the session's preferences live inside a package.
fn prefs_path(folder: &Path) -> PathBuf {
    folder.join(PREFS)
}

/// Write `document` and `prefs` into `folder` as a bare package: no audio
/// copied, every path left as it is.
///
/// What an autosave wants — cheap enough to do every half minute, and
/// readable by [`open_folder`] for as long as the audio it names is where it
/// was. Through a temp file and a rename each, so a crash mid-write leaves the
/// previous copy rather than half of this one.
pub fn write_bare(
    document: &Document,
    prefs: &SessionPrefs,
    folder: &Path,
) -> Result<(), PackageError> {
    std::fs::create_dir_all(folder)?;
    let doc = doc_path(folder);
    crate::file::write(document, &doc)?;
    write_prefs(prefs, folder)
}

/// Write the preferences beside the document: the metronome, the count-in,
/// the monitor folds, the grid and the quantize size.
fn write_prefs(prefs: &SessionPrefs, folder: &Path) -> Result<(), PackageError> {
    let json = serde_json::to_vec_pretty(prefs)?;
    crate::file::put(&prefs_path(folder), &json)?;
    Ok(())
}

/// Read the preferences from a package, or the defaults.
///
/// **Missing is not an error, and neither is malformed.** Older projects have
/// no `prefs.json`, and a preference file is never worth refusing to open a
/// project over — the worst case is a metronome in the wrong state, against a
/// song that will not load.
fn read_prefs(folder: &Path) -> SessionPrefs {
    std::fs::read(prefs_path(folder))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// Save `document` as a compressed `.applause` archive.
///
/// Staged through a temp folder, with links to the audio rather than copies of
/// it — so all of [`save_folder`]'s relocation safety applies unchanged — then zipped and renamed into place. **Atomic at
/// the destination**: a previously-saved good archive survives a crash, an I/O
/// error or a full disk during the write.
pub fn save_archive(
    document: &Document,
    prefs: &SessionPrefs,
    zip_path: &Path,
) -> Result<SaveReport, PackageError> {
    save_archive_with(document, prefs, None, zip_path)
}

/// [`save_archive`], with these bytes as the package's
/// [preview](crate::glance::PREVIEW).
pub fn save_archive_with(
    document: &Document,
    prefs: &SessionPrefs,
    preview: Option<&[u8]>,
    zip_path: &Path,
) -> Result<SaveReport, PackageError> {
    let staging = staging_dir();
    let tmp = crate::file::temp_sibling(zip_path);
    // The prefs ride into the zip for free: staging goes through `save_into`,
    // which writes them, and `zip_folder` takes whatever is there.
    let result = save_into(document, prefs, &staging, true).and_then(|report| {
        if let Some(bytes) = preview {
            std::fs::write(staging.join(crate::glance::name_for(bytes)), bytes)?;
        }
        zip_folder(&staging, &tmp)?;
        crate::file::settle(&tmp, zip_path)?;
        Ok(report)
    });
    let _ = std::fs::remove_dir_all(&staging);
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp); // leave the prior good archive intact
    }
    result
}

/// A unique temp directory for staging a package before zipping it.
fn staging_dir() -> PathBuf {
    std::env::temp_dir().join(format!(
        "applause-package-stage-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ))
}

// --- compression ------------------------------------------------------------

fn zip_io(e: zip::result::ZipError) -> std::io::Error {
    std::io::Error::other(e)
}

/// Whether `path` is a single-file `.applause` **archive** rather than a folder.
///
/// Decided by the zip local-file-header magic, not by the extension: both forms
/// of a package are named `Song.applause`, so the name cannot tell them apart,
/// and a stray non-zip file must not be mistaken for one.
pub fn is_archive(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    let mut magic = [0u8; 4];
    std::fs::File::open(path)
        .and_then(|mut f| f.read_exact(&mut magic))
        .is_ok()
        && magic == [0x50, 0x4b, 0x03, 0x04]
}

/// Compress a package folder into a single deflate archive, preserving the
/// on-disk layout as entry names.
pub fn zip_folder(src_folder: &Path, zip_path: &Path) -> std::io::Result<()> {
    let file = std::fs::File::create(zip_path)?;
    let mut zip = zip::ZipWriter::new(file);
    // ZIP64, so a single take over 4 GB doesn't abort the write.
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .large_file(true);
    let mut stack = vec![src_folder.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir)? {
            let path = entry?.path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            let Ok(rel) = path.strip_prefix(src_folder) else {
                continue;
            };
            // Build the entry name from path COMPONENTS joined by '/'. A blanket
            // `replace('\\', "/")` would corrupt a Unix filename that legitimately
            // contains a backslash — zip entries use '/' whatever the platform.
            let name = rel
                .components()
                .map(|c| c.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/");
            let opts = match crate::glance::is_preview(&name) {
                true => crate::glance::stored(),
                false => opts,
            };
            zip.start_file(name, opts).map_err(zip_io)?;
            std::io::copy(&mut std::fs::File::open(&path)?, &mut zip)?;
        }
    }
    zip.finish().map_err(zip_io)?;
    Ok(())
}

/// Extract the one entry called `name` to the file `to`.
pub fn unzip_one(zip_path: &Path, name: &Path, to: &Path) -> std::io::Result<u64> {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(zip_path)?).map_err(zip_io)?;
    let name = name.to_string_lossy().replace(std::path::MAIN_SEPARATOR, "/");
    let mut entry = archive.by_name(&name).map_err(zip_io)?;
    std::io::copy(&mut entry, &mut std::fs::File::create(to)?)
}

/// Extract an archive into `dest`, reproducing its layout.
///
/// An entry whose name would escape `dest` — a zip-slip `../..` or an absolute
/// path — is skipped: opening a project must never write outside the directory
/// the caller named.
pub fn unzip_to(zip_path: &Path, dest: &Path) -> std::io::Result<()> {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(zip_path)?).map_err(zip_io)?;
    std::fs::create_dir_all(dest)?;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(zip_io)?;
        let Some(rel) = entry.enclosed_name() else {
            continue;
        }; // None = a traversal name
        let out = dest.join(rel);
        if entry.is_dir() {
            std::fs::create_dir_all(&out)?;
        } else {
            if let Some(parent) = out.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::io::copy(&mut entry, &mut std::fs::File::create(&out)?)?;
        }
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::clip::ClipCommand;
    use crate::ids::{ClipId, TrackId};
    use crate::track::{TrackCommand, TrackKind};
    use applause_time::MusicalTime;

    pub(crate) fn scratch(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "applause_pkg_{tag}_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    fn write_file(path: &Path, bytes: &[u8]) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, bytes).unwrap();
    }

    /// A one-audio-track document referencing `src`.
    fn doc_with_audio(src: &Path) -> Document {
        let mut d = Document::default();
        d.apply(TrackCommand::Add {
            id: TrackId(1),
            kind: TrackKind::Audio,
            name: "vox".into(),
        });
        d.apply(ClipCommand::AddAudio {
            track: TrackId(1),
            clip: ClipId(10),
            source: AudioSource::File(src.to_path_buf()),
            start: MusicalTime::ZERO,
            len: MusicalTime::from_beats(4.0),
            offset_samples: 0,
        });
        d
    }

    fn source_of(d: &Document) -> AudioSource {
        d.tracks[0].audio_clips[0].source.clone()
    }

    #[test]
    fn layout_and_resolution_helpers() {
        let folder = Path::new("/proj/Song.applause");
        assert_eq!(
            doc_path(folder),
            Path::new("/proj/Song.applause/project.json")
        );
        assert_eq!(audio_subdir(folder), Path::new("/proj/Song.applause/audio"));
        assert_eq!(
            resolve_audio(folder, Path::new("audio/rec0001.wav")),
            Path::new("/proj/Song.applause/audio/rec0001.wav")
        );
        assert_eq!(
            resolve_audio(folder, Path::new("/elsewhere/x.wav")),
            Path::new("/elsewhere/x.wav")
        );
        // A 1.0 legacy path was CWD-relative, not folder-relative.
        let legacy = resolve_audio(folder, Path::new("applause-recordings/rec0003.wav"));
        assert_eq!(
            legacy,
            std::env::current_dir()
                .unwrap()
                .join("applause-recordings/rec0003.wav")
        );
        assert!(
            !legacy.starts_with(folder),
            "a legacy path must not be re-rooted under the package"
        );
    }

    #[test]
    fn locate_doc_handles_a_folder_or_a_file() {
        let dir = scratch("locate");
        let (folder, doc) = locate_doc(&dir);
        assert_eq!((folder, doc), (dir.clone(), dir.join("project.json")));
        let f = dir.join("project.json");
        write_file(&f, b"{}");
        assert_eq!(locate_doc(&f), (dir.clone(), f));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn relocate_copies_dedups_and_disambiguates() {
        let root = scratch("reloc");
        let audio = root.join("Song.applause/audio");
        let a = root.join("one/vox.wav");
        let b = root.join("two/vox.wav");
        write_file(&a, b"ONE");
        write_file(&b, b"TWO");

        let mut r = AudioRelocator::new(&audio);
        assert_eq!(r.relocate(&a).unwrap(), Path::new("audio/vox.wav"));
        assert_eq!(
            r.relocate(&a).unwrap(),
            Path::new("audio/vox.wav"),
            "same source → one copy"
        );
        assert_eq!(
            r.relocate(&b).unwrap(),
            Path::new("audio/vox-2.wav"),
            "a clash gets a suffix"
        );
        assert_eq!(std::fs::read(audio.join("vox.wav")).unwrap(), b"ONE");
        assert_eq!(std::fs::read(audio.join("vox-2.wav")).unwrap(), b"TWO");
        assert_eq!(
            std::fs::read_dir(&audio).unwrap().count(),
            2,
            "exactly two files copied"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn relocate_never_copies_a_file_onto_itself() {
        // Re-saving a project opened from its own folder. A self-copy truncates
        // the WAV, and the take is gone.
        let root = scratch("selfcopy");
        let audio = root.join("Song.applause/audio");
        let inplace = audio.join("rec0001.wav");
        write_file(&inplace, b"PRECIOUS-AUDIO");
        let mut r = AudioRelocator::new(&audio);
        assert_eq!(
            r.relocate(&inplace).unwrap(),
            Path::new("audio/rec0001.wav")
        );
        assert_eq!(
            std::fs::read(&inplace).unwrap(),
            b"PRECIOUS-AUDIO",
            "intact, not truncated"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn reserve_in_place_protects_an_in_folder_wav_from_a_same_named_import() {
        let root = scratch("reserve");
        let audio = root.join("Song.applause/audio");
        let in_folder = audio.join("vox.wav");
        write_file(&in_folder, b"IN-FOLDER-KEEP");
        let ext = root.join("dl/vox.wav");
        write_file(&ext, b"EXTERNAL-NEW");

        let mut r = AudioRelocator::new(&audio);
        r.reserve_in_place(&in_folder);
        r.reserve_in_place(&ext); // external: no-op
                                  // The external is relocated FIRST and still cannot take the name.
        assert_eq!(r.relocate(&ext).unwrap(), Path::new("audio/vox-2.wav"));
        assert_eq!(r.relocate(&in_folder).unwrap(), Path::new("audio/vox.wav"));
        assert_eq!(
            std::fs::read(&in_folder).unwrap(),
            b"IN-FOLDER-KEEP",
            "NOT overwritten"
        );
        assert_eq!(
            std::fs::read(audio.join("vox-2.wav")).unwrap(),
            b"EXTERNAL-NEW"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn relocate_skips_a_missing_source_and_creates_nothing() {
        let root = scratch("missing");
        let audio = root.join("p/audio");
        let mut r = AudioRelocator::new(&audio);
        assert_eq!(r.relocate(&root.join("nope.wav")), None);
        assert!(
            !audio.exists(),
            "a save with nothing to copy leaves no audio dir"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_saved_folder_is_portable_and_opens_where_it_lands() {
        // The whole point of the format: save, move the folder, open it there.
        let root = scratch("portable");
        let src = root.join("elsewhere/vox.wav");
        write_file(&src, b"AUDIO");
        let folder = root.join("Song.applause");
        let report =
            save_folder(&doc_with_audio(&src), &Default::default(), &folder).expect("save");
        assert!(report.is_complete(), "nothing was left out: {report:?}");

        // On disk the path is relative — that is what makes the move survivable.
        let raw = std::fs::read_to_string(doc_path(&folder)).unwrap();
        assert!(raw.contains("audio/vox.wav"), "stored relative:\n{raw}");
        assert!(
            !raw.contains("elsewhere"),
            "the original location is not baked in:\n{raw}"
        );

        let moved = root.join("moved/Song.applause");
        std::fs::create_dir_all(moved.parent().unwrap()).unwrap();
        std::fs::rename(&folder, &moved).unwrap();
        let opened = open_folder(&moved).expect("opens after the move");
        assert_eq!(
            source_of(&opened.document),
            AudioSource::File(moved.join("audio/vox.wav")),
            "resolved against wherever the folder now is"
        );
        assert_eq!(opened.origin, Origin::Native);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn re_saving_an_opened_project_keeps_its_audio_intact() {
        // Open → save → open again. The second save's sources are the package's
        // own files; if it copied them onto themselves the audio would be gone.
        let root = scratch("resave");
        let src = root.join("ext/vox.wav");
        write_file(&src, b"PRECIOUS");
        let folder = root.join("Song.applause");
        save_folder(&doc_with_audio(&src), &Default::default(), &folder).expect("first save");
        let opened = open_folder(&folder).expect("open");
        save_folder(&opened.document, &Default::default(), &folder).expect("second save");
        assert_eq!(
            std::fs::read(folder.join("audio/vox.wav")).unwrap(),
            b"PRECIOUS"
        );
        assert_eq!(
            std::fs::read_dir(folder.join("audio")).unwrap().count(),
            1,
            "no duplicate copy was made"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_document_handed_to_save_is_not_modified() {
        let root = scratch("nomutate");
        let src = root.join("vox.wav");
        write_file(&src, b"AUDIO");
        let doc = doc_with_audio(&src);
        save_folder(&doc, &Default::default(), &root.join("Song.applause")).expect("save");
        assert_eq!(
            source_of(&doc),
            AudioSource::File(src),
            "the caller's paths still point at the source"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn stashed_takes_are_packaged_too() {
        // An alternate take is audio the user can still select; leaving it out
        // would make the comp un-restorable on another machine.
        let root = scratch("takes");
        let active = root.join("ext/take-a.wav");
        let alt = root.join("ext/take-b.wav");
        write_file(&active, b"A");
        write_file(&alt, b"B");

        let mut d = doc_with_audio(&active);
        d.apply(ClipCommand::AddAudio {
            track: TrackId(1),
            clip: ClipId(11),
            source: AudioSource::File(alt.clone()),
            start: MusicalTime::ZERO,
            len: MusicalTime::from_beats(4.0),
            offset_samples: 0,
        });
        d.apply(crate::takes::TakeCommand::Stash {
            track: TrackId(1),
            comp: crate::ids::CompId(12),
            stash: ClipId(10),
            active: ClipId(11),
        });
        assert_eq!(d.tracks[0].takes.len(), 1, "one take got stashed");

        let folder = root.join("Song.applause");
        assert!(save_folder(&d, &Default::default(), &folder)
            .expect("save")
            .is_complete());
        assert_eq!(
            std::fs::read(folder.join("audio/take-a.wav")).unwrap(),
            b"A",
            "the stashed take"
        );
        assert_eq!(
            std::fs::read(folder.join("audio/take-b.wav")).unwrap(),
            b"B",
            "the active take"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn what_a_plugin_plays_is_packaged_and_undone_like_a_clips() {
        use crate::ids::ProcessorId;
        use crate::plugin::{BuiltinId, Patch, PluginCommand, PluginRef, PluginSlot};
        use crate::track::TrackCommand;

        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("kick.wav");
        write_file(&src, b"boom");
        let mut history = crate::History::new(Document::default());
        let track = TrackId(1);
        let slot = PluginSlot::Instrument;
        let patch = |sounds: Vec<AudioSource>| {
            let patch = Patch {
                state: Some([7; 3].into()),
                sounds,
                ..Patch::default()
            };
            PluginCommand::SetPatch { track, slot, patch }
        };
        history.edit(
            TrackCommand::Add {
                id: track,
                name: "Pads".into(),
                kind: crate::track::TrackKind::Midi,
            },
        );
        history.edit(
            PluginCommand::Insert {
                track,
                slot,
                id: ProcessorId(9),
                plugin: PluginRef::Builtin(BuiltinId::Sampler),
            },
        );
        let bare = history.document().clone();
        history.edit(patch(vec![AudioSource::File(src.clone())]));
        let full = history.document().clone();
        let mut told = bare.clone();
        for event in history.undo() {
            told.fold(&event);
        }
        assert_eq!((history.document(), &told), (&bare, &bare));
        history.redo();
        assert_eq!(history.document(), &full);

        let folder = dir.path().join("Song.applause");
        let report = save_folder(&full, &SessionPrefs::default(), &folder).unwrap();
        assert!(report.is_complete());
        std::fs::remove_file(&src).unwrap();
        let opened = open_folder(&folder).unwrap().document;
        let played = &opened.tracks[0].instrument.as_ref().unwrap().sounds;
        let [AudioSource::File(at)] = &played[..] else {
            panic!("{played:?}")
        };
        assert!(at.starts_with(&folder) && std::fs::read(at).unwrap() == b"boom");
    }

    #[test]
    fn a_missing_source_is_reported_and_keeps_its_path() {
        let root = scratch("report");
        let gone = root.join("never-existed.wav");
        let folder = root.join("Song.applause");
        let report = save_folder(&doc_with_audio(&gone), &Default::default(), &folder)
            .expect("save still succeeds");
        assert_eq!(report.unpackaged, vec![AudioSource::File(gone.clone())]);
        assert!(!report.is_complete());
        let opened = open_folder(&folder).expect("open");
        assert_eq!(
            source_of(&opened.document),
            AudioSource::File(gone),
            "path kept, not dropped"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_missing_source_keeps_its_stored_path_rather_than_gaining_a_local_one() {
        // Saving a package to a new location while one file is missing (an
        // external drive not plugged in, say). The stored path must come out
        // exactly as it went in: rewriting `audio/vox.wav` to an absolute path
        // under whichever folder this machine saved to would bake a local path
        // into a portable file, for a file that isn't there to justify it.
        let root = scratch("keeppath");
        let mut d = doc_with_audio(Path::new("audio/vox.wav"));
        d.tracks[0].audio_clips[0].source = AudioSource::File("audio/vox.wav".into());
        let folder = root.join("Elsewhere.applause");
        let report = save_folder(&d, &Default::default(), &folder).expect("save");
        assert_eq!(
            report.unpackaged,
            vec![AudioSource::File(folder.join("audio/vox.wav"))],
            "the report names where we looked"
        );

        let raw = std::fs::read_to_string(doc_path(&folder)).unwrap();
        assert!(
            raw.contains("audio/vox.wav"),
            "the stored path is unchanged:\n{raw}"
        );
        assert!(
            !raw.contains(root.to_str().unwrap()),
            "no local path was baked in:\n{raw}"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_save_reserves_in_package_names_before_copying_whatever_the_clip_order() {
        // The two-pass save, tested through `save_folder` rather than through the
        // relocator — because the hazard is the *save* visiting clips in an
        // order that lets an import overwrite a file another clip still points
        // at. With one pass it depends on which clip comes first; with two it
        // cannot happen, so both orders must give the same answer.
        for external_first in [true, false] {
            let root = scratch(if external_first {
                "order-ext"
            } else {
                "order-own"
            });
            let folder = root.join("Song.applause");
            let in_package = folder.join("audio/vox.wav");
            write_file(&in_package, b"IN-PACKAGE-KEEP");
            let external = root.join("dl/vox.wav");
            write_file(&external, b"IMPORTED-NEW");

            let (first, second) = if external_first {
                (external.clone(), in_package.clone())
            } else {
                (in_package.clone(), external.clone())
            };
            let mut d = doc_with_audio(&first);
            d.apply(ClipCommand::AddAudio {
                track: TrackId(1),
                clip: ClipId(11),
                source: AudioSource::File(second),
                start: MusicalTime::from_beats(4.0),
                len: MusicalTime::from_beats(4.0),
                offset_samples: 0,
            });

            let report = save_folder(&d, &Default::default(), &folder).expect("save");
            assert!(report.is_complete(), "both files exist: {report:?}");
            assert_eq!(
                std::fs::read(&in_package).unwrap(),
                b"IN-PACKAGE-KEEP",
                "external_first={external_first}: the in-package audio was overwritten"
            );
            assert_eq!(
                std::fs::read(folder.join("audio/vox-2.wav")).unwrap(),
                b"IMPORTED-NEW",
                "external_first={external_first}: the import landed under its own name"
            );
            let _ = std::fs::remove_dir_all(&root);
        }
    }

    #[test]
    fn open_and_save_is_a_fixed_point_even_when_the_audio_is_gone() {
        // Open roots `audio/vox.wav` against the folder; if save then wrote
        // that absolute path back, every cycle would bake this machine's
        // directory deeper into a portable file. Two cycles is enough to catch
        // it: the first save is where it would appear.
        let root = scratch("cycle");
        let folder = root.join("Song.applause");
        let mut d = doc_with_audio(Path::new("x"));
        d.tracks[0].audio_clips[0].source = AudioSource::File("audio/vox.wav".into());
        save_folder(&d, &Default::default(), &folder).expect("save");

        let mut previous = std::fs::read_to_string(doc_path(&folder)).unwrap();
        for cycle in 1..=2 {
            let opened = open_folder(&folder).expect("open");
            assert_eq!(
                source_of(&opened.document),
                AudioSource::File(folder.join("audio/vox.wav")),
                "cycle {cycle}: open roots the path, as it should"
            );
            let report = save_folder(&opened.document, &Default::default(), &folder).expect("save");
            assert_eq!(
                report.unpackaged,
                vec![AudioSource::File(folder.join("audio/vox.wav"))],
                "cycle {cycle}: the missing audio is still reported"
            );
            let now = std::fs::read_to_string(doc_path(&folder)).unwrap();
            assert_eq!(now, previous, "cycle {cycle} rewrote the document");
            assert!(
                now.contains("\"audio/vox.wav\""),
                "cycle {cycle}: still relative:\n{now}"
            );
            previous = now;
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_nested_audio_path_is_copied_in_rather_than_flattened() {
        // `audio/stems/vox.wav` is not `audio/vox.wav`. Treating it as though it
        // were would store a path with no file at the end of it.
        let root = scratch("nested");
        let audio = root.join("Song.applause/audio");
        let nested = audio.join("stems/vox.wav");
        write_file(&nested, b"NESTED");
        let mut r = AudioRelocator::new(&audio);
        assert_eq!(
            r.relocate(&nested).unwrap(),
            Path::new("audio/vox.wav"),
            "copied in, not renamed"
        );
        assert_eq!(
            std::fs::read(audio.join("vox.wav")).unwrap(),
            b"NESTED",
            "the copy is real"
        );
        assert_eq!(
            std::fs::read(&nested).unwrap(),
            b"NESTED",
            "and the original is intact"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn an_unresolved_session_take_is_reported_rather_than_silently_lost() {
        let root = scratch("take-src");
        let mut d = Document::default();
        d.apply(TrackCommand::Add {
            id: TrackId(1),
            kind: TrackKind::Audio,
            name: "v".into(),
        });
        d.apply(ClipCommand::AddAudio {
            track: TrackId(1),
            clip: ClipId(10),
            source: AudioSource::Take(7),
            start: MusicalTime::ZERO,
            len: MusicalTime::BEAT,
            offset_samples: 0,
        });
        let report =
            save_folder(&d, &Default::default(), &root.join("Song.applause")).expect("save");
        assert_eq!(report.unpackaged, vec![AudioSource::Take(7)]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn an_archive_round_trips_and_is_recognised_by_its_magic() {
        let root = scratch("archive");
        let src = root.join("ext/vox.wav");
        write_file(&src, b"AUDIO-BYTES");
        let zip = root.join("Song.applause"); // a FILE, same name as a folder would be
        save_archive(&doc_with_audio(&src), &Default::default(), &zip).expect("save archive");

        assert_eq!(
            classify(&zip),
            Kind::Archive,
            "detected by content, not extension"
        );
        assert!(zip.is_file());

        let work = root.join("work");
        let opened = open_archive(&zip, &work).expect("open archive");
        assert_eq!(
            source_of(&opened.document),
            AudioSource::File(work.join("audio/vox.wav"))
        );
        assert_eq!(
            std::fs::read(work.join("audio/vox.wav")).unwrap(),
            b"AUDIO-BYTES"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_failed_archive_save_leaves_the_previous_one_intact() {
        let root = scratch("atomic");
        let zip = root.join("Song.applause");
        save_archive(&Document::default(), &Default::default(), &zip).expect("first save");
        let good = std::fs::read(&zip).unwrap();

        // Make the rename fail by turning the destination into a non-empty
        // directory — the archive is still written to the temp first.
        std::fs::remove_file(&zip).unwrap();
        std::fs::create_dir_all(zip.join("occupied")).unwrap();
        assert!(
            save_archive(&Document::default(), &Default::default(), &zip).is_err(),
            "the save fails"
        );
        assert!(zip.is_dir(), "the destination is untouched");

        // And the ordinary case leaves no temp behind.
        std::fs::remove_dir_all(&zip).unwrap();
        std::fs::write(&zip, &good).unwrap();
        save_archive(&Document::default(), &Default::default(), &zip)
            .expect("save over an existing archive");
        let leftovers: Vec<_> = std::fs::read_dir(&root)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n.contains(".saving-"))
            .collect();
        assert!(
            leftovers.is_empty(),
            "no temp files orphaned: {leftovers:?}"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn zip_preserves_a_filename_containing_a_backslash() {
        // A backslash is a legal Unix filename char; a blanket replace turned
        // `weird\take.wav` into a nested entry and lost the clip.
        let root = scratch("backslash");
        let src = root.join("work");
        write_file(
            &audio_subdir(&src).join("weird\\take.wav"),
            b"ODD-NAME-AUDIO",
        );
        let zip = root.join("Song.applause");
        zip_folder(&src, &zip).expect("zip");
        let out = root.join("out");
        unzip_to(&zip, &out).expect("unzip");
        assert_eq!(
            std::fs::read(audio_subdir(&out).join("weird\\take.wav")).unwrap(),
            b"ODD-NAME-AUDIO"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_traversing_archive_entry_cannot_write_outside_the_destination() {
        let root = scratch("zipslip");
        let zip_path = root.join("evil.applause");
        {
            let mut zip = zip::ZipWriter::new(std::fs::File::create(&zip_path).unwrap());
            zip.start_file::<_, ()>("../escaped.txt", zip::write::SimpleFileOptions::default())
                .unwrap();
            std::io::Write::write_all(&mut zip, b"PWNED").unwrap();
            zip.start_file::<_, ()>("project.json", zip::write::SimpleFileOptions::default())
                .unwrap();
            std::io::Write::write_all(
                &mut zip,
                crate::file::to_json(&Document::default()).as_bytes(),
            )
            .unwrap();
            zip.finish().unwrap();
        }
        let dest = root.join("dest");
        unzip_to(&zip_path, &dest).expect("extracts, skipping the unsafe entry");
        assert!(
            !root.join("escaped.txt").exists(),
            "nothing was written outside the destination"
        );
        assert!(
            dest.join("project.json").exists(),
            "the safe entry still landed"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_plain_file_is_not_an_archive() {
        let root = scratch("notzip");
        let f = root.join("plain.applause");
        write_file(&f, b"not a zip at all");
        assert!(!is_archive(&f));
        assert_eq!(classify(&f), Kind::Document);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_new_file_does_not_overwrite_one_an_undo_could_bring_back() {
        let root = scratch("undo-name");
        let (one, two) = (root.join("one/kick.wav"), root.join("two/kick.wav"));
        write_file(&one, b"ONE");
        write_file(&two, b"TWO");
        let folder = root.join("Song.applause");
        save_folder(&doc_with_audio(&one), &Default::default(), &folder).expect("save");
        // What the undo history holds once the project has been opened.
        let before = open_folder(&folder).expect("open").document;

        save_folder(&doc_with_audio(&two), &Default::default(), &folder).expect("save again");

        let AudioSource::File(kept) = source_of(&before) else {
            panic!("a file")
        };
        assert_eq!(std::fs::read(kept).unwrap(), b"ONE", "the first recording was overwritten");
        let _ = std::fs::remove_dir_all(&root);
    }
}
