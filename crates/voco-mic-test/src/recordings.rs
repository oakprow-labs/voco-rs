use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf, absolute};

use voco_testdata::{Audio, read_wav, write_wav};

/// Finder leaves it behind in a folder that looks empty.
const LEFT_BY_FINDER: &str = ".DS_Store";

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
        let unusable = |error| format!("{} cannot be used: {error}", folder.display());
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

    pub(crate) fn save(&self, round: &str, line: usize, sound: &Audio) -> Result<(), String> {
        let file = file(&self.0, round, line);
        fs::write(&file, write_wav(sound))
            .map_err(|e| format!("{} could not be saved: {e}", file.display()))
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

/// The recording of a line that a [`SaveFolder`] once saved. `None` if it has none.
pub(crate) fn load(folder: &Path, round: &str, line: usize) -> Result<Option<Audio>, String> {
    let file = file(folder, round, line);
    let audio = match fs::read(&file) {
        Ok(bytes) => read_wav(&bytes).map_err(|e| e.to_string()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => Err(error.to_string()),
    };
    audio
        .map(Some)
        .map_err(|e| format!("{} cannot be used: {e}", file.display()))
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
