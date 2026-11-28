//! Cooperative cancellation for long renders.

use std::sync::atomic::{AtomicBool, Ordering};

use crate::error::{EngineError, ErrorCode, Result};

/// A flag one thread sets and another polls. Share it behind an `Arc`.
///
/// Work stops at the next check, which happens between lines and between the stages
/// of a render. A single operation that is already running (a large resize, say) is
/// not interrupted halfway, so cancel latency is bounded by the slowest operation.
#[derive(Debug, Default)]
pub struct CancelToken {
    flag: AtomicBool,
}

impl CancelToken {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.flag.store(true, Ordering::SeqCst);
    }

    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.flag.load(Ordering::SeqCst)
    }

    /// `Err(E_CANCELLED)` once the token has been cancelled.
    pub fn check(&self) -> Result<()> {
        if self.is_cancelled() {
            Err(EngineError::new(
                ErrorCode::Cancelled,
                "the render was cancelled",
            ))
        } else {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fresh_token_passes_and_a_cancelled_one_fails_with_the_cancel_code() {
        let token = CancelToken::new();
        assert!(token.check().is_ok());
        token.cancel();
        assert!(token.is_cancelled());
        assert_eq!(token.check().unwrap_err().code, ErrorCode::Cancelled);
    }
}
