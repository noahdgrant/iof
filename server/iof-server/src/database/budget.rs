//! How long a request may wait for the database, in all: `database_wait_ms`. See
//! "Refusing what it cannot serve" in the server design's decision on turns by project.
//!
//! The edge gives each request a [`Budget`] as it arrives and runs the request within it,
//! so every wait of the request's own task for the database draws on it, whichever path
//! waits: a connection of the pool, a turn, and on PostgreSQL each lock and statement,
//! which `lock_timeout` and `statement_timeout` bound. Only those waits use it up: time
//! with decision hooks, a signer, a field source or a plugin, which have timeouts of their
//! own, does not. Whatever is left, no wait goes past nine tenths of the request timeout
//! from its arrival. Timed work, which answers no one, runs within a budget of
//! [`Budget::each_transaction`]: `database_wait_ms` for each transaction, and one that runs
//! out tries again at its next tick. Other work outside a request, such as a command's,
//! has none and waits as it did.

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use tokio::time::Instant;

tokio::task_local! {
    static BUDGET: Budget;
}

/// One request's wait for the database: what it may wait in all, what it has waited, the
/// time no wait goes past, and whether a wait ran out.
#[derive(Clone, Debug)]
pub struct Budget(Arc<Inner>);

#[derive(Debug)]
struct Inner {
    wait: Duration,
    /// Nine tenths of the request timeout after its arrival, which leaves a tenth to roll
    /// back and answer.
    cap: Mutex<Instant>,
    /// Timed work's: each wait for a connection, which begins a transaction, has all of
    /// `wait` again.
    each: bool,
    waited: Mutex<Duration>,
    ran_out: AtomicBool,
    /// A change to a project or the install has begun.
    changing: AtomicBool,
    /// The request took the database again after a change began, so the change may have
    /// committed.
    may_have_committed: AtomicBool,
    /// The request is an operator's change, whose waits for a connection go first.
    operator: AtomicBool,
    /// The request has taken the database before, so its next wait is of one under way.
    taken: AtomicBool,
}

impl Budget {
    /// The budget of a request arriving now: `wait` for the database in all, and no wait
    /// past nine tenths of `request_timeout` from now.
    pub fn new(wait: Duration, request_timeout: Duration) -> Self {
        Self::with(wait, request_timeout.mul_f64(0.9), false)
    }

    /// The budget of timed work: `wait` for each transaction, which begins with its wait
    /// for a connection.
    pub fn each_transaction(wait: Duration) -> Self {
        Self::with(wait, wait, true)
    }

    fn with(wait: Duration, to_cap: Duration, each: bool) -> Self {
        Self(Arc::new(Inner {
            wait,
            cap: Mutex::new(Instant::now() + to_cap),
            each,
            waited: Mutex::default(),
            ran_out: AtomicBool::new(false),
            changing: AtomicBool::new(false),
            may_have_committed: AtomicBool::new(false),
            operator: AtomicBool::new(false),
            taken: AtomicBool::new(false),
        }))
    }

    /// Runs `work` within this budget: every wait for the database it makes on its task
    /// draws on it.
    pub async fn scope<F: Future>(self, work: F) -> F::Output {
        BUDGET.scope(self, work).await
    }

    /// The budget of the request this task serves, if it serves one.
    pub(crate) fn current() -> Option<Self> {
        BUDGET.try_with(Clone::clone).ok()
    }

    /// `database_wait_ms`, which `Retry-After` is drawn from.
    pub fn wait(&self) -> Duration {
        self.0.wait
    }

    fn waited(&self) -> Duration {
        *self
            .0
            .waited
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Counts `waited` against the budget.
    pub(crate) fn spend(&self, waited: Duration) {
        let mut total = self
            .0
            .waited
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *total += waited;
    }

    /// How long the next wait may last: what is left of the budget, and no later than the
    /// cap.
    pub(crate) fn left(&self) -> Duration {
        let cap = *self
            .0
            .cap
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let to_cap = cap.saturating_duration_since(Instant::now());
        self.0.wait.saturating_sub(self.waited()).min(to_cap)
    }

    /// How long the request may wait for a serving connection: until half of its budget is
    /// spent when it is its first, and what is left of the budget otherwise. Requests take
    /// their first in the order they came, so past capacity each would reach it just before
    /// its budget ran out, do part of its work and be refused, and hardly any would be
    /// answered. One that takes it has half of its budget left to finish in. An operator's
    /// change goes before those, and timed work, which answers no one, tries again, so
    /// both have all of it.
    fn left_to_take_serving(&self) -> Duration {
        if self.0.each || self.queue() != super::queues::Queue::Arrived {
            return self.left();
        }
        (self.0.wait / 2)
            .saturating_sub(self.waited())
            .min(self.left())
    }

    /// The time a `COMMIT` needs, a tenth of the budget: with less left a transaction
    /// rolls back instead, as a commit cannot be cut short once it writes.
    pub(crate) fn margin(&self) -> Duration {
        self.0.wait / 10
    }

    /// Whether a wait of the request ran out, the budget is spent or the cap has passed.
    pub fn ran_out(&self) -> bool {
        self.0.ran_out.load(Ordering::Relaxed) || self.left().is_zero()
    }

    pub(crate) fn run_out(&self) {
        self.0.ran_out.store(true, Ordering::Relaxed);
    }

    /// Notes that a change to a project or the install has begun.
    pub(crate) fn changing(&self) {
        self.0.changing.store(true, Ordering::Relaxed);
    }

    /// Whether part of the request may have committed: it took the database again after a
    /// change began, which a transaction that writes ends before, committed or not.
    pub fn may_have_committed(&self) -> bool {
        self.0.may_have_committed.load(Ordering::Relaxed)
    }

    /// Notes that the request is an operator's change: through the API, the web UI, MCP or
    /// a plugin's `call` route. Its waits for a connection are served first.
    pub(crate) fn operator(&self) {
        self.0.operator.store(true, Ordering::Relaxed);
    }

    /// The queue the request's next wait for a serving connection joins.
    pub(crate) fn queue(&self) -> super::queues::Queue {
        use super::queues::Queue;
        if self.0.operator.load(Ordering::Relaxed) {
            Queue::Change
        } else if self.0.taken.load(Ordering::Relaxed) {
            Queue::UnderWay
        } else {
            Queue::Arrived
        }
    }

    /// Notes that the request has taken a serving connection, so its next is of a request
    /// under way.
    pub(crate) fn took_serving(&self) {
        self.0.taken.store(true, Ordering::Relaxed);
    }

    /// For timed work, gives the wait about to begin all of `database_wait_ms` again, as a
    /// new transaction, which waits as one that has just arrived.
    fn renew(&self) {
        if !self.0.each {
            return;
        }
        *self
            .0
            .cap
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Instant::now() + self.0.wait;
        *self
            .0
            .waited
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Duration::ZERO;
        self.0.ran_out.store(false, Ordering::Relaxed);
        self.0.taken.store(false, Ordering::Relaxed);
    }

    /// Notes that the request takes the database, which ends any change before.
    fn taking(&self) {
        if self.0.changing.load(Ordering::Relaxed) {
            self.0.may_have_committed.store(true, Ordering::Relaxed);
        }
    }

    /// The statements that bound each lock wait and each statement of a PostgreSQL
    /// transaction to what the next wait may last, for the round trip that begins it.
    /// Rounded up, so PostgreSQL gives up no sooner than that.
    pub(crate) fn postgres_timeouts(&self) -> String {
        let left = self.left();
        let milliseconds =
            left.as_millis() + u128::from(!left.subsec_nanos().is_multiple_of(1_000_000));
        let milliseconds = milliseconds.max(1);
        format!(
            "SET LOCAL lock_timeout = {milliseconds}; SET LOCAL statement_timeout = {milliseconds}"
        )
    }
}

/// Whether a failure is a wait that ran out: for a connection of a pool, or on PostgreSQL
/// a lock or a statement that `lock_timeout` or `statement_timeout` ended. It notes so in
/// the request's budget.
pub(crate) fn ran_out(error: &sqlx::Error) -> bool {
    let out = matches!(error, sqlx::Error::PoolTimedOut) || super::is_out_of_time(error);
    if out && let Some(budget) = Budget::current() {
        budget.run_out();
    }
    out
}

/// Runs `waiting`, a wait for the database, for no longer than what is left of the
/// request's budget, and counts how long it took against it.
pub(crate) async fn bounded<T>(
    waiting: impl Future<Output = Result<T, sqlx::Error>>,
) -> Result<T, sqlx::Error> {
    bounded_by(Budget::left, waiting).await
}

/// As [`bounded`], for `waiting` that takes a serving connection: see
/// [`Budget::left_to_take_serving`].
pub(crate) async fn taking_serving<T>(
    waiting: impl Future<Output = Result<T, sqlx::Error>>,
) -> Result<T, sqlx::Error> {
    bounded_by(Budget::left_to_take_serving, waiting).await
}

async fn bounded_by<T>(
    left: impl FnOnce(&Budget) -> Duration,
    waiting: impl Future<Output = Result<T, sqlx::Error>>,
) -> Result<T, sqlx::Error> {
    let Some(budget) = Budget::current() else {
        return waiting.await;
    };
    budget.renew();
    budget.taking();
    let left = left(&budget);
    if left.is_zero() {
        budget.run_out();
        return Err(sqlx::Error::PoolTimedOut);
    }
    let started = Instant::now();
    let waited = tokio::time::timeout(left, waiting).await;
    budget.spend(started.elapsed());
    match waited {
        Ok(result) => result.inspect_err(|error| {
            ran_out(error);
        }),
        Err(_) => {
            budget.run_out();
            Err(sqlx::Error::PoolTimedOut)
        }
    }
}

/// Why a `COMMIT` did not commit, or may have.
#[derive(Debug)]
pub(crate) enum Uncommitted {
    /// The request had too little time left for it, so the transaction was rolled back.
    OutOfTime,
    /// It failed on the way to the database, so it may have committed: the one outcome the
    /// copy cannot know.
    Unknown(sqlx::Error),
    /// The database refused it, so nothing was kept.
    Failed(sqlx::Error),
}

/// Commits `transaction` if the request has time left for it, a tenth of its budget: a
/// commit cannot be cut short, so one begun at the deadline could outlast it.
pub(crate) async fn commit(
    transaction: sqlx::Transaction<'static, sqlx::Any>,
) -> Result<(), Uncommitted> {
    if let Some(budget) = Budget::current()
        && budget.left() < budget.margin()
    {
        budget.run_out();
        // Rolled back as it is dropped.
        drop(transaction);
        return Err(Uncommitted::OutOfTime);
    }
    match transaction.commit().await {
        Ok(()) => Ok(()),
        Err(error @ sqlx::Error::Io(_)) => Err(Uncommitted::Unknown(error)),
        Err(error) if ran_out(&error) => Err(Uncommitted::OutOfTime),
        Err(error) => Err(Uncommitted::Failed(error)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn a_wait_is_bounded_by_the_budget_left_or_the_cap_whichever_is_sooner() {
        let short = Budget::new(Duration::from_millis(500), Duration::from_secs(10));
        let long = Budget::new(Duration::from_millis(9_500), Duration::from_secs(10));

        assert_eq!(short.left(), Duration::from_millis(500));
        assert_eq!(long.left(), Duration::from_secs(9));
    }

    /// Time spent outside the database, such as with a decision hook, uses none of it.
    #[tokio::test(start_paused = true)]
    async fn only_waits_for_the_database_use_the_budget_up() {
        let budget = Budget::new(Duration::from_millis(500), Duration::from_secs(10));
        let waiting = || async {
            tokio::time::sleep(Duration::from_millis(200)).await;
            Ok::<(), sqlx::Error>(())
        };

        budget.clone().scope(bounded(waiting())).await.unwrap();
        tokio::time::sleep(Duration::from_secs(5)).await;

        assert_eq!(budget.left(), Duration::from_millis(300));
        assert!(!budget.ran_out());
        budget.clone().scope(bounded(waiting())).await.unwrap();
        assert_eq!(budget.left(), Duration::from_millis(100));
    }

    /// Timed work has all of `database_wait_ms` for each transaction, where a request has
    /// it for all of them.
    #[tokio::test(start_paused = true)]
    async fn timed_work_has_the_whole_wait_for_each_transaction() {
        let waiting = || async {
            tokio::time::sleep(Duration::from_millis(200)).await;
            Ok::<(), sqlx::Error>(())
        };
        let request = Budget::new(Duration::from_millis(300), Duration::from_secs(10));
        let timed = Budget::each_transaction(Duration::from_millis(300));

        for budget in [&request, &timed] {
            budget.clone().scope(bounded(waiting())).await.unwrap();
        }
        let second = request.clone().scope(bounded(waiting())).await;
        let timed_second = timed.clone().scope(bounded(waiting())).await;

        assert!(matches!(second, Err(sqlx::Error::PoolTimedOut)));
        timed_second.unwrap();
        let out = timed
            .clone()
            .scope(bounded(std::future::pending::<Result<(), sqlx::Error>>()))
            .await;
        assert!(matches!(out, Err(sqlx::Error::PoolTimedOut)));
    }

    #[tokio::test(start_paused = true)]
    async fn a_wait_past_what_is_left_runs_out_and_says_so() {
        let budget = Budget::new(Duration::from_millis(200), Duration::from_secs(10));

        let waited = budget
            .clone()
            .scope(bounded(std::future::pending::<Result<(), sqlx::Error>>()))
            .await;

        assert!(matches!(waited, Err(sqlx::Error::PoolTimedOut)));
        assert!(budget.ran_out());
    }

    /// A request that has just arrived gives up its wait for a connection with half of its
    /// budget left, so one that is served has time to finish. One under way, an operator's
    /// change and timed work wait for all of it.
    #[tokio::test(start_paused = true)]
    async fn only_a_request_that_has_just_arrived_stops_waiting_for_a_connection_at_half() {
        let wait = Duration::from_millis(400);
        let request = || Budget::new(wait, Duration::from_secs(10));
        let (authenticated, under_way, change) = (request(), request(), request());
        authenticated.spend(Duration::from_millis(150));
        under_way.took_serving();
        change.operator();

        for (budget, lasts) in [
            (request(), 200),
            (authenticated, 50),
            (under_way, 400),
            (change, 400),
            (Budget::each_transaction(wait), 400),
        ] {
            let started = Instant::now();
            let waited = budget
                .clone()
                .scope(taking_serving(std::future::pending::<
                    Result<(), sqlx::Error>,
                >()))
                .await;

            assert!(matches!(waited, Err(sqlx::Error::PoolTimedOut)));
            assert_eq!(started.elapsed(), Duration::from_millis(lasts));
            assert!(budget.ran_out());
        }
    }

    #[tokio::test(start_paused = true)]
    async fn postgresql_gives_up_no_sooner_than_the_wait_may_last() {
        let budget = Budget::new(Duration::from_micros(1_500), Duration::from_secs(10));

        assert_eq!(
            budget.postgres_timeouts(),
            "SET LOCAL lock_timeout = 2; SET LOCAL statement_timeout = 2"
        );
    }
}
