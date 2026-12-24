//! Answers that take long to work out, kept in memory for callers that ask the same.

use std::collections::HashMap;
use std::hash::Hash;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// An answer is kept this many times as long as it took to work out, so however many ask,
/// and however often, it is worked out for at most a fifth of the time. One that is quick
/// is hardly kept at all.
const KEPT: u32 = 4;

struct Kept<V> {
    answer: Arc<V>,
    version: i64,
    until: Instant,
}

type Slot<V> = Arc<tokio::sync::Mutex<Option<Kept<V>>>>;

pub(crate) struct Shared<K, V>(Mutex<HashMap<K, Slot<V>>>);

impl<K, V> Default for Shared<K, V> {
    fn default() -> Self {
        Self(Mutex::default())
    }
}

impl<K: Eq + Hash, V> Shared<K, V> {
    /// The answer kept for `key`, or else the one `work` gives. Those who ask for the same
    /// key at once wait for one of them to work it out; when that one gives up, the next
    /// does. `version` is of what the answer is made from, as it was before `work`, and an
    /// answer made from an older one is not used.
    pub(crate) async fn get<E>(
        &self,
        key: K,
        version: i64,
        work: impl Future<Output = Result<V, E>>,
    ) -> Result<Arc<V>, E> {
        let slot = self.slot(key);
        let mut kept = slot.lock().await;
        if let Some(kept) = kept
            .as_ref()
            .filter(|kept| kept.version >= version && Instant::now() < kept.until)
        {
            return Ok(kept.answer.clone());
        }
        let begun = Instant::now();
        let answer = Arc::new(work.await?);
        let took: Duration = begun.elapsed();
        *kept = Some(Kept {
            answer: answer.clone(),
            version,
            until: Instant::now() + took * KEPT,
        });
        Ok(answer)
    }

    /// The slot of `key`. Those nobody waits for whose answer is no longer kept are dropped.
    fn slot(&self, key: K) -> Slot<V> {
        let now = Instant::now();
        // Each use is whole on its own, so a panic leaves nothing half done.
        let mut slots = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        slots.retain(|_, slot| {
            Arc::strong_count(slot) > 1
                || slot
                    .try_lock()
                    .is_ok_and(|kept| kept.as_ref().is_some_and(|kept| now < kept.until))
        });
        slots.entry(key).or_default().clone()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::convert::Infallible;

    use super::*;

    /// Counts how often the answer is worked out, which takes `took`.
    struct Work {
        times: Cell<u32>,
        took: Duration,
    }

    impl Work {
        fn taking(milliseconds: u64) -> Self {
            Self {
                times: Cell::new(0),
                took: Duration::from_millis(milliseconds),
            }
        }

        async fn done(&self) -> Result<u32, Infallible> {
            self.times.set(self.times.get() + 1);
            // pause: how long the work takes, which says how long its answer is kept.
            tokio::time::sleep(self.took).await;
            Ok(self.times.get())
        }
    }

    #[tokio::test]
    async fn those_who_ask_at_once_and_soon_after_share_one_answer() {
        let (shared, work) = (Shared::default(), Work::taking(500));

        let (one, two) = tokio::join!(
            shared.get("page", 1, work.done()),
            shared.get("page", 1, work.done())
        );
        let later = shared.get("page", 1, work.done()).await;

        assert_eq!([*one.unwrap(), *two.unwrap(), *later.unwrap()], [1, 1, 1]);
    }

    #[tokio::test]
    async fn another_key_and_a_newer_version_are_worked_out_again() {
        let (shared, work) = (Shared::default(), Work::taking(100));

        for (key, version, times) in [("a", 1, 1), ("b", 1, 2), ("a", 2, 3)] {
            let answer = shared.get(key, version, work.done()).await;
            assert_eq!(*answer.unwrap(), times, "{key} {version}");
        }
    }

    #[tokio::test]
    async fn an_answer_is_dropped_after_a_while() {
        let (shared, work) = (Shared::default(), Work::taking(20));
        shared.get("a", 1, work.done()).await.unwrap();
        // pause: longer than the answer is kept.
        tokio::time::sleep(Duration::from_secs(1)).await;

        assert_eq!(*shared.get("b", 1, work.done()).await.unwrap(), 2);

        assert_eq!(shared.0.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn when_the_one_who_works_it_out_gives_up_the_next_does() {
        let (shared, work) = (Shared::default(), Work::taking(300));
        let impatient = async {
            let asked = shared.get("a", 1, work.done());
            tokio::time::timeout(Duration::from_millis(50), asked).await
        };

        let (given_up, answer) = tokio::join!(impatient, shared.get("a", 1, work.done()));

        assert!(given_up.is_err());
        assert_eq!(*answer.unwrap(), 2);
    }
}
