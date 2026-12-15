use std::time::Duration;

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct AdapterOptions {
    pub reply_timeout: Duration,
    pub exit_grace: Duration,
}

impl Default for AdapterOptions {
    fn default() -> Self {
        Self {
            reply_timeout: Duration::from_secs(5),
            exit_grace: Duration::from_secs(1),
        }
    }
}

impl AdapterOptions {
    pub fn reply_timeout(mut self, value: Duration) -> Self {
        self.reply_timeout = value;
        self
    }

    pub fn exit_grace(mut self, value: Duration) -> Self {
        self.exit_grace = value;
        self
    }
}
