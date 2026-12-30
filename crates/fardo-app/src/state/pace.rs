//! How fast a task goes and how long it has left, from the bytes it says it has done.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// How much of the past counts for the speed.
const MEMORY: Duration = Duration::from_secs(4);
/// The first moments say nothing: the disk cache fills, the threads start.
const WARM_UP: Duration = Duration::from_millis(800);

/// The last measures of a task.
#[derive(Debug, Default)]
pub struct Pace {
    measures: VecDeque<(Instant, u64)>,
}

impl Pace {
    /// Notes how many bytes are done.
    pub fn note(&mut self, now: Instant, done: u64) {
        self.measures.push_back((now, done));
        while self.measures.len() > 2
            && self
                .measures
                .front()
                .is_some_and(|(then, _)| now.duration_since(*then) > MEMORY)
        {
            self.measures.pop_front();
        }
    }

    /// Forgets the past, after a pause.
    pub fn restart(&mut self) {
        self.measures.clear();
    }

    /// Bytes per second, once there is enough to say it.
    pub fn speed(&self) -> Option<f64> {
        let (first, before) = self.measures.front()?;
        let (last, after) = self.measures.back()?;
        let time = last.duration_since(*first);
        (time >= WARM_UP && after > before)
            .then(|| after.saturating_sub(*before) as f64 / time.as_secs_f64())
    }

    /// How long until `total`, at the speed of now.
    pub fn left(&self, total: u64) -> Option<Duration> {
        let (_, done) = self.measures.back()?;
        let left = total.saturating_sub(*done) as f64 / self.speed()?;
        Duration::try_from_secs_f64(left).ok()
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn the_speed_is_the_one_of_the_last_seconds() {
        let start = Instant::now();
        let at = |millis| start + Duration::from_millis(millis);
        let mut pace = Pace::default();
        assert_eq!(pace.speed(), None);
        pace.note(at(0), 0);
        pace.note(at(200), 1000);
        assert_eq!(pace.speed(), None, "too soon");
        pace.note(at(1000), 1000);
        assert_eq!(pace.speed(), Some(1000.0));
        assert_eq!(pace.left(3000), Some(Duration::from_secs(2)));
        for second in 2..20 {
            pace.note(at(second * 1000), 1000 + (second - 1) * 10);
        }
        assert_eq!(pace.speed(), Some(10.0));
        pace.restart();
        assert_eq!(pace.left(10), None);
    }

    #[test]
    fn a_task_that_does_not_advance_has_no_time_left() {
        let start = Instant::now();
        let mut pace = Pace::default();
        pace.note(start, 5);
        pace.note(start + Duration::from_secs(2), 5);
        assert_eq!(pace.left(10), None);
    }
}
