use crate::Error;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LicenseAllowList {
    allowed: Vec<String>,
}

impl Default for LicenseAllowList {
    fn default() -> Self {
        Self::new(Vec::<String>::new())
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

    pub fn allows(&self, _license: &str) -> bool {
        false
    }

    pub fn check(&self, dataset: &str, license: &str) -> Result<(), Error> {
        let _ = (dataset, license);
        Err(Error::NotImplemented)
    }
}
