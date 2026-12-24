use std::ffi::OsString;
use std::path::PathBuf;

/// The options of the command line. Each takes a directory.
#[derive(Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Options {
    /// Where the files of the model are.
    pub model: Option<PathBuf>,
    /// Where to save the recordings.
    pub save: Option<PathBuf>,
    /// Where the recordings of an earlier test are, to use in place of a microphone.
    pub from: Option<PathBuf>,
}

impl Options {
    /// Reads the arguments after the program's name. `None` if one is unknown, twice or without a
    /// directory, or if there is both a folder to save to and one to read from.
    pub fn parse(arguments: impl IntoIterator<Item = OsString>) -> Option<Self> {
        let is_option = |argument: &OsString| argument.to_string_lossy().starts_with("--");
        let mut options = Self::default();
        let mut arguments = arguments.into_iter();
        while let Some(name) = arguments.next() {
            let directory = match name.to_str()? {
                "--model" => &mut options.model,
                "--save" => &mut options.save,
                "--from" => &mut options.from,
                _ => return None,
            };
            let value = arguments.next().filter(|value| !is_option(value))?;
            if directory.replace(value.into()).is_some() {
                return None;
            }
        }
        (options.save.is_none() || options.from.is_none()).then_some(options)
    }
}
