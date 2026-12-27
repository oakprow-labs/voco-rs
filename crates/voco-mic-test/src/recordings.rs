use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf, absolute};

use voco_testdata::{Audio, read_wav, write_wav};

use crate::LINES;
use crate::session::ROUNDS;

/// Finder leaves it behind in a folder that looks empty.
const LEFT_BY_FINDER: &str = ".DS_Store";

/// Below this a sample grows into so many for the model that a small file can fill the memory.
const LOWEST_RATE: u32 = 8_000;

/// A folder to save recordings of a voice in, empty at first.
///
/// Its text says where it is and how to delete it.
#[derive(Debug)]
pub struct SaveFolder(PathBuf);

impl SaveFolder {
    /// Makes a new folder, or takes one that is empty.
    ///
    /// # Errors
    ///
    /// Returns a text for the user when the folder is inside a git work tree, from where the
    /// recordings could be published, when it holds something already, or when it cannot be
    /// examined or made.
    pub fn create(folder: &Path) -> Result<Self, String> {
        let unusable = |error| unusable(folder, error);
        let path = resolve(folder).map_err(unusable)?;
        let name = path.display();
        if path.is_file() {
            return Err(format!("{name} is a file, not a folder."));
        }
        for folder in path.ancestors() {
            let git = folder.join(".git");
            let has_git = git.try_exists().map_err(|error| {
                let git = git.display();
                format!("{name} cannot be used, because {git} cannot be examined: {error}")
            })?;
            if has_git {
                return Err(format!(
                    "{name} is not a safe place for recordings of your voice, because it belongs \
                     to the git repository in {} and could be published with it. Name a folder \
                     outside of it.",
                    folder.display()
                ));
            }
        }
        if !path.exists() {
            fs::create_dir(&path).map_err(unusable)?;
        }
        for entry in fs::read_dir(&path).map_err(unusable)? {
            if entry.map_err(unusable)?.file_name() != LEFT_BY_FINDER {
                return Err(format!(
                    "{name} is not empty. Name a new folder, so that nothing in this one is \
                     replaced."
                ));
            }
        }
        Ok(Self(path))
    }

    /// Saves the recording of a line in place of an earlier one, which stays as it was if this
    /// fails.
    pub(crate) fn save(&self, round: &str, line: usize, sound: &Audio) -> Result<(), String> {
        let file = file(&self.0, round, line);
        let unfinished = file.with_extension("part");
        fs::write(&unfinished, write_wav(sound))
            .and_then(|()| fs::rename(&unfinished, &file))
            .map_err(|error| {
                // It may not even exist, and the first error is the one to show.
                let _ = fs::remove_file(&unfinished);
                format!("{} could not be saved: {error}", file.display())
            })
    }
}

impl fmt::Display for SaveFolder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let path = self.0.display().to_string();
        let quoted = path.replace('\'', r"'\''");
        write!(
            f,
            "The folder for your recordings:\n\n    {path}\n\nThis command deletes it, with all \
             that is in it:\n\n    rm -rf '{quoted}'"
        )
    }
}

/// The recordings that an earlier test saved in a folder.
#[derive(Debug)]
pub struct SavedRecordings(pub(crate) PathBuf);

impl SavedRecordings {
    /// Looks for them, without reading them yet.
    ///
    /// # Errors
    ///
    /// Returns a text for the user when the folder has none or cannot be examined.
    pub fn find(folder: &Path) -> Result<Self, String> {
        for (round, _) in ROUNDS {
            for line in 1..=LINES.len() {
                let file = file(folder, round, line);
                if file.try_exists().map_err(|e| unusable(&file, e))? {
                    return Ok(Self(folder.into()));
                }
            }
        }
        Err(format!(
            "There are no recordings of this test in {}. Their names are quiet-01.wav, \
             quiet-02.wav and so on.",
            folder.display()
        ))
    }

    /// The recording of a line. `None` if it has none.
    pub(crate) fn load(&self, round: &str, line: usize) -> Result<Option<Audio>, String> {
        let file = file(&self.0, round, line);
        match fs::read(&file) {
            Ok(bytes) => {
                let sound = read_wav(&bytes).map_err(|e| unusable(&file, e))?;
                let rate = sound.sample_rate;
                if rate < LOWEST_RATE {
                    let why = format!("its sample rate of {rate} Hz is below {LOWEST_RATE} Hz");
                    return Err(unusable(&file, why));
                }
                Ok(Some(sound))
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(unusable(&file, error)),
        }
    }
}

fn unusable(path: &Path, error: impl fmt::Display) -> String {
    format!("{} cannot be used: {error}", path.display())
}

fn file(folder: &Path, round: &str, line: usize) -> PathBuf {
    folder.join(format!("{round}-{line:02}.wav"))
}

/// The full path without links. The folder itself may be missing, but not the one it is in.
fn resolve(folder: &Path) -> io::Result<PathBuf> {
    folder.canonicalize().or_else(|error| {
        if error.kind() != io::ErrorKind::NotFound {
            return Err(error);
        }
        let folder = absolute(folder)?;
        match (folder.parent(), folder.file_name()) {
            (Some(parent), Some(name)) => Ok(parent.canonicalize()?.join(name)),
            _ => Err(error),
        }
    })
}
