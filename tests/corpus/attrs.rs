/// Retry the operation.
#[inline]
pub fn retry() {}

// not a doc for anything

const RETRY: u32 = 3;

impl Client {
    /// how often to retry
    const MAX_RETRY: u32 = 5;
}

rgtest!(retry_case, |dir: Dir, mut cmd: TestCommand| {
    cmd.arg("--retry");
});
