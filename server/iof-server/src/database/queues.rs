//! The order requests take a serving connection in, and one to authenticate on: operators' changes first, then the
//! next transaction of a request under way, then every other request in the order it
//! came. See "Refusing what it cannot serve" in the server design's decision on turns by
//! project.
//!
//! One waiter at a time waits in the pool itself, holding the [`Pass`]; the rest wait here,
//! in their queues. When the holder has its connection, or gives up, the pass goes to the
//! first queue with a waiter, except that after a change it goes to the oldest waiter of
//! the other queues, if there is one: so check-ins keep at least half of one connection
//! while changes keep coming, and a change waits for no more than the request on the
//! connection and one other. A waiter that gives up, as when its client has gone, leaves
//! its queue and takes no connection.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError};

use tokio::sync::oneshot;

/// Which queue a wait for a serving connection joins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Queue {
    /// An operator's change: through the API, the web UI, MCP or a plugin's `call` route.
    Change = 0,
    /// The next transaction of a request already under way, such as a check-in storing its
    /// set.
    UnderWay = 1,
    /// Every other request, check-ins, reads, timed work and plugins' calls alike.
    Arrived = 2,
}

/// The queues of one pool.
#[derive(Default)]
pub(crate) struct Queues(Arc<Mutex<State>>);

#[derive(Default)]
struct State {
    /// Whether a waiter holds the pass.
    held: bool,
    /// Whether the pass last went to a change.
    after_change: bool,
    /// The number of the next waiter, by which the oldest is found.
    next: u64,
    waiting: [VecDeque<(u64, oneshot::Sender<()>)>; 3],
}

impl State {
    /// Gives the pass to the next waiter, or lets it go when there is none.
    fn pass_on(&mut self) {
        loop {
            let Some(queue) = self.pick() else {
                self.held = false;
                return;
            };
            let Some((_, waiter)) = self.waiting[queue].pop_front() else {
                continue;
            };
            if waiter.send(()).is_ok() {
                self.after_change = queue == Queue::Change as usize;
                return;
            }
        }
    }

    fn pick(&self) -> Option<usize> {
        let others = [Queue::UnderWay as usize, Queue::Arrived as usize];
        if self.after_change {
            let oldest = others
                .into_iter()
                .filter_map(|queue| self.waiting[queue].front().map(|(at, _)| (*at, queue)))
                .min();
            if let Some((_, queue)) = oldest {
                return Some(queue);
            }
        }
        (0..3).find(|queue| !self.waiting[*queue].is_empty())
    }
}

impl Queues {
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        // Each use is a few calls on the queues that do not panic, so they stay whole.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits in `queue` for the pass, to wait for a connection of the pool with.
    pub(crate) async fn pass(&self, queue: Queue) -> Pass {
        let receiver = {
            let mut state = self.state();
            if !state.held {
                state.held = true;
                state.after_change = queue == Queue::Change;
                return Pass(Some(self.0.clone()));
            }
            let (sender, receiver) = oneshot::channel();
            let at = state.next;
            state.next += 1;
            state.waiting[queue as usize].push_back((at, sender));
            receiver
        };
        let mut waiting = Waiting {
            queues: self.0.clone(),
            receiver,
            given: false,
        };
        // The sender is only dropped once it has sent.
        let _ = (&mut waiting.receiver).await;
        waiting.given = true;
        Pass(Some(self.0.clone()))
    }
}

/// A wait for the pass, which passes it on should it come as the wait is given up.
struct Waiting {
    queues: Arc<Mutex<State>>,
    receiver: oneshot::Receiver<()>,
    given: bool,
}

impl Drop for Waiting {
    fn drop(&mut self) {
        if self.given {
            return;
        }
        self.receiver.close();
        if self.receiver.try_recv().is_ok() {
            self.queues
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .pass_on();
        }
    }
}

/// The right to wait in the pool itself. Dropped once the connection is taken, or the wait
/// given up, it goes to the next waiter.
pub(crate) struct Pass(Option<Arc<Mutex<State>>>);

impl Drop for Pass {
    fn drop(&mut self) {
        if let Some(queues) = self.0.take() {
            queues
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .pass_on();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    /// Waits until `queues` holds `count` waiters, as each joins from a task of its own.
    async fn queued(queues: &Queues, count: usize) {
        for _ in 0..1_000 {
            if queues
                .state()
                .waiting
                .iter()
                .map(VecDeque::len)
                .sum::<usize>()
                == count
            {
                return;
            }
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        panic!("the waiters did not queue");
    }

    /// Starts a waiter in `queue` that, given the pass, says `name` and lets it go.
    fn wait(
        queues: &Arc<Queues>,
        queue: Queue,
        name: &'static str,
        order: &tokio::sync::mpsc::UnboundedSender<&'static str>,
    ) -> tokio::task::JoinHandle<()> {
        let (queues, order) = (queues.clone(), order.clone());
        tokio::spawn(async move {
            let _pass = queues.pass(queue).await;
            order.send(name).unwrap();
        })
    }

    #[tokio::test]
    async fn changes_go_first_and_after_a_change_the_oldest_other_waiter() {
        let queues = Arc::new(Queues::default());
        let (order, mut said) = tokio::sync::mpsc::unbounded_channel();
        let held = queues.pass(Queue::Arrived).await;
        let mut waiters = Vec::new();
        for (queue, name) in [
            (Queue::Arrived, "check-in 1"),
            (Queue::Arrived, "check-in 2"),
            (Queue::UnderWay, "storing"),
            (Queue::Change, "disable 1"),
            (Queue::Change, "disable 2"),
        ] {
            waiters.push(wait(&queues, queue, name, &order));
            queued(&queues, waiters.len()).await;
        }

        drop(held);
        for waiter in waiters {
            waiter.await.unwrap();
        }

        let mut served = Vec::new();
        while let Ok(name) = said.try_recv() {
            served.push(name);
        }
        assert_eq!(
            served,
            [
                "disable 1",
                "check-in 1",
                "disable 2",
                "check-in 2",
                "storing"
            ]
        );
    }

    /// A request whose client has gone leaves its queue, and the pass is not lost to it.
    #[tokio::test]
    async fn a_waiter_that_gives_up_takes_nothing_and_the_next_is_served() {
        let queues = Arc::new(Queues::default());
        let (order, mut said) = tokio::sync::mpsc::unbounded_channel();
        let held = queues.pass(Queue::Arrived).await;
        let gone = wait(&queues, Queue::Arrived, "gone", &order);
        queued(&queues, 1).await;
        let next = wait(&queues, Queue::Arrived, "next", &order);
        queued(&queues, 2).await;

        gone.abort();
        let _ = gone.await;
        drop(held);
        next.await.unwrap();

        assert_eq!(said.try_recv(), Ok("next"));
        assert!(said.try_recv().is_err());
        assert!(!queues.state().held);
    }
}
