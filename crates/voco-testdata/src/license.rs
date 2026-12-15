use crate::Error;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LicenseAllowList {
    allowed: Vec<String>,
}

impl Default for LicenseAllowList {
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
    pub fn new<I, S>(allowed: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            allowed: allowed.into_iter().map(Into::into).collect(),
        }
    }

    pub fn allows(&self, license: &str) -> bool {
        self.allowed
            .iter()
            .any(|allowed| allowed.eq_ignore_ascii_case(license))
    }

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
