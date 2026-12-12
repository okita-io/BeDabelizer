//! Cooperative cancellation for long renders.

use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::error::{EngineError, ErrorCode, Result};

/// A flag one thread sets and another polls. Share it behind an `Arc`.
///
/// Work stops at the next check, which happens between lines and between the stages
/// of a render. A single operation that is already running (a large resize, say) is
/// not interrupted halfway, so cancel latency is bounded by the slowest operation.
///
/// A clone shares the flag, so a long operation can poll the token of the render it
/// belongs to through [`scope`] and [`check_current`].
#[derive(Debug, Default, Clone)]
pub struct CancelToken {
    flag: Arc<AtomicBool>,
}

thread_local! {
    static CURRENT: RefCell<Option<CancelToken>> = const { RefCell::new(None) };
}

/// Makes `token` the one [`check_current`] polls on this thread, until dropped.
pub struct Scope(Option<CancelToken>);

#[must_use]
pub fn scope(token: &CancelToken) -> Scope {
    Scope(CURRENT.with(|cell| cell.replace(Some(token.clone()))))
}

impl Drop for Scope {
    fn drop(&mut self) {
        CURRENT.with(|cell| *cell.borrow_mut() = self.0.take());
    }
}

/// Checks the token of the render running on this thread. Passes outside a render.
pub fn check_current() -> Result<()> {
    CURRENT.with(|cell| cell.borrow().as_ref().map_or(Ok(()), CancelToken::check))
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

    #[test]
    fn the_scoped_token_is_polled_on_this_thread_only_while_in_scope() {
        assert!(check_current().is_ok());
        let token = CancelToken::new();
        let outer = scope(&token);
        assert!(check_current().is_ok());
        token.cancel();
        let other = std::thread::spawn(check_current).join().unwrap();
        assert!(other.is_ok(), "another thread has no scope");
        assert_eq!(check_current().unwrap_err().code, ErrorCode::Cancelled);
        drop(outer);
        assert!(check_current().is_ok(), "leaving the scope restores none");
    }
}
