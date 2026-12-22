use std::time::Duration;

/// Timeouts for [`AdapterStt`](crate::AdapterStt) and
/// [`AdapterTts`](crate::AdapterTts). Start from [`AdapterOptions::default`]
/// and change fields with the setters.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct AdapterOptions {
    /// How long the adapter waits on the child: for its hello, and, once the
    /// input has ended or a flush is unanswered, for each gap between its
    /// messages. A gap is counted only while the stream is waiting for the next
    /// message, so a consumer that is slow to poll does not use it up. A quiet
    /// child is not timed out while input still flows. A
    /// reply that arrives exactly at the timeout counts as late, and the run
    /// ends with an error. A value too long to add to the clock, such as
    /// `Duration::MAX`, means no deadline. Default 5 seconds.
    pub reply_timeout: Duration,
    /// How long a child gets to exit by itself after its pipes are closed
    /// before it is killed. Default 1 second.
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
    /// Sets [`reply_timeout`](AdapterOptions::reply_timeout).
    pub fn reply_timeout(mut self, value: Duration) -> Self {
        self.reply_timeout = value;
        self
    }

    /// Sets [`exit_grace`](AdapterOptions::exit_grace).
    pub fn exit_grace(mut self, value: Duration) -> Self {
        self.exit_grace = value;
        self
    }
}
