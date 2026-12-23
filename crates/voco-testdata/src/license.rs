use crate::Error;

/// The licences a dataset may carry for its clips to be fetched and read.
///
/// Identifiers are compared case-insensitively (SPDX style, for example
/// `CC-BY-4.0`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LicenseAllowList {
    allowed: Vec<String>,
}

impl Default for LicenseAllowList {
    /// The list of licences that are free for commercial use with no share-alike:
    /// `CC-BY-4.0`, `CC0-1.0`, `Apache-2.0`, `MIT`, `BSD-2-Clause`,
    /// `BSD-3-Clause`, `ISC`, `Zlib` and `LicenseRef-PublicDomain`.
    fn default() -> Self {
        Self::new([
            "CC-BY-4.0",
            "CC0-1.0",
            "Apache-2.0",
            "MIT",
            "BSD-2-Clause",
            "BSD-3-Clause",
            "ISC",
            "Zlib",
            "LicenseRef-PublicDomain",
        ])
    }
}

impl LicenseAllowList {
    /// A list that allows exactly the given identifiers.
    pub fn new<I, S>(allowed: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            allowed: allowed.into_iter().map(Into::into).collect(),
        }
    }

    /// Whether `license` is on the list, ignoring ASCII case. The match is exact
    /// otherwise: there is no parsing of SPDX expressions.
    pub fn allows(&self, license: &str) -> bool {
        self.allowed
            .iter()
            .any(|allowed| allowed.eq_ignore_ascii_case(license))
    }

    /// Checks `license` of the dataset named `dataset`.
    ///
    /// # Errors
    ///
    /// Returns [`Error::LicenseNotAllowed`] if [`allows`](Self::allows) is false.
    pub fn check(&self, dataset: &str, license: &str) -> Result<(), Error> {
        if self.allows(license) {
            Ok(())
        } else {
            Err(Error::LicenseNotAllowed {
                dataset: dataset.into(),
                license: license.into(),
            })
        }
    }
}
