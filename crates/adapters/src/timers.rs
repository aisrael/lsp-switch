//! Timers on the Tokio clock.

use std::collections::HashMap;
use std::time::Duration;

use lsp_switch_core::id::TimerId;
use lsp_switch_core::ports::Clock;
use tokio::time::Instant;

/// The timers that run.
#[derive(Debug, Default)]
pub struct Timers {
    deadlines: HashMap<TimerId, Instant>,
}

impl Timers {
    /// Waits for the next timer and removes it. Without timers, this waits forever.
    pub async fn next(&mut self) -> TimerId {
        let next = self.deadlines.iter().min_by_key(|(_, deadline)| **deadline);
        let Some((timer, deadline)) = next else {
            return std::future::pending().await;
        };
        let (timer, deadline) = (*timer, *deadline);
        tokio::time::sleep_until(deadline).await;
        self.deadlines.remove(&timer);
        timer
    }
}

impl Clock for Timers {
    fn set_timer(&mut self, timer: TimerId, after: Duration) {
        self.deadlines.insert(timer, Instant::now() + after);
    }

    fn cancel_timer(&mut self, timer: TimerId) {
        self.deadlines.remove(&timer);
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use lsp_switch_core::id::TimerId;
    use lsp_switch_core::ports::Clock;

    use super::Timers;

    #[tokio::test]
    async fn fires_in_order_and_not_after_a_cancel() {
        let mut timers = Timers::default();
        timers.set_timer(TimerId(1), Duration::from_millis(20));
        timers.set_timer(TimerId(2), Duration::from_millis(5));
        timers.set_timer(TimerId(3), Duration::ZERO);
        timers.cancel_timer(TimerId(3));
        assert_eq!(timers.next().await, TimerId(2));
        assert_eq!(timers.next().await, TimerId(1));
        let none = tokio::time::timeout(Duration::from_millis(30), timers.next()).await;
        assert!(none.is_err());
    }
}
