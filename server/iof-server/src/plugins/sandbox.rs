//! The sandbox: one call of one export of a plugin's component, in a new instance, under
//! the plugin's memory and time limits (IOF-196, IOF-201, IOF-202). It is the only part of
//! the server that names Wasmtime.
//!
//! The component gets WASI with nothing of the machine: no file, no environment, no
//! socket, and without the clock grant, clocks that stand still. What else it can do is
//! what `host` answers.

use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use wasmtime::component::{Component, HasSelf, Linker, ResourceTable};
use wasmtime::{Config, Engine, ResourceLimiter, Store, UpdateDeadline};
use wasmtime_wasi::p2::pipe::MemoryOutputPipe;
use wasmtime_wasi::{HostMonotonicClock, HostWallClock, WasiCtx, WasiCtxView, WasiView};

use super::host::Context;

wasmtime::component::bindgen!({
    path: "wit",
    world: "plugin",
    imports: { default: async },
    exports: { default: async },
});

pub(super) use iof::plugin::host as interface;

/// How often a running component is stopped to see whether its time is up.
const EPOCH: Duration = Duration::from_millis(10);

/// How much of a component's stderr is kept, where a panic says what happened.
const STDERR_BYTES: usize = 64 * 1024;

/// How many things of the host's, such as streams, a component may hold at once.
const HELD: usize = 1024;

static ENGINE: LazyLock<Result<Engine, String>> = LazyLock::new(|| {
    let failed =
        |error: &dyn std::fmt::Display| format!("cannot set up the plugin sandbox: {error}");
    let mut config = Config::new();
    config.wasm_component_model(true).epoch_interruption(true);
    let engine = Engine::new(&config).map_err(|error| failed(&error))?;
    let ticking = engine.weak();
    std::thread::Builder::new()
        .name("iof-plugin-epoch".to_owned())
        .spawn(move || {
            while let Some(engine) = ticking.upgrade() {
                engine.increment_epoch();
                std::thread::sleep(EPOCH);
            }
        })
        .map_err(|error| failed(&error))?;
    Ok(engine)
});

/// A component ready to run.
#[derive(Clone)]
pub(super) struct Compiled(Component);

/// Compiles a component. It takes a while, so call it off the server's own thread.
pub(super) fn compile(bytes: &[u8]) -> Result<Compiled, String> {
    let engine = ENGINE.as_ref().map_err(Clone::clone)?;
    let component = Component::from_binary(engine, bytes)
        .map_err(|error| format!("not a WebAssembly component: {error:#}"))?;
    super::needs::built_for_this_server(bytes)?;
    Ok(Compiled(component))
}

/// What a call may use, which the operator sets.
#[derive(Debug, Clone, Copy)]
pub(super) struct Limits {
    pub memory_bytes: u64,
    /// The component's own time. What an operator API call waits for is not counted, and
    /// what other host functions wait on the server for is not counted up to this long again.
    pub call_timeout: Duration,
}

/// The time a call has used. An operator API call is not the component's time, so the clock
/// is stopped while one runs. Other waits on the server stop it only up to the call's limit
/// in all, after which waiting counts.
#[derive(Debug)]
pub(super) struct Meter {
    budget: Duration,
    spent: Mutex<Spent>,
}

#[derive(Debug)]
struct Spent {
    started: Instant,
    excused: Duration,
    operating_since: Option<Instant>,
    /// What host functions waited on the server, such as for the database, so far, which
    /// is excused only up to the budget.
    waited: Duration,
    waiting_since: Option<Instant>,
}

impl Meter {
    fn new(budget: Duration) -> Self {
        Self {
            budget,
            spent: Mutex::new(Spent {
                started: Instant::now(),
                excused: Duration::ZERO,
                operating_since: None,
                waited: Duration::ZERO,
                waiting_since: None,
            }),
        }
    }

    fn spent(&self) -> MutexGuard<'_, Spent> {
        // Each use writes whole values, so a panic leaves it whole.
        self.spent.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The component's own time so far. What host functions waited on the server is not
    /// counted, up to the budget, so a call that waits runs at most twice its limit, and one
    /// that loops on a host function is still stopped.
    fn used(&self) -> Duration {
        let spent = self.spent();
        let operating = spent
            .operating_since
            .map_or(Duration::ZERO, |since| since.elapsed());
        let waiting = spent
            .waiting_since
            .map_or(Duration::ZERO, |since| since.elapsed());
        let waited = (spent.waited + waiting).min(self.budget);
        spent
            .started
            .elapsed()
            .saturating_sub(spent.excused + operating + waited)
    }

    /// How much of the budget is left, which is none once it is used up.
    fn left(&self) -> Duration {
        self.budget.saturating_sub(self.used())
    }

    /// How long a request the call makes may wait for its answer: what is left of the
    /// budget, less a tenth of the budget, so that a request that gets no answer fails in
    /// time for the plugin to go on from it, and does not stop the plugin.
    pub(super) fn request_may_take(&self) -> Duration {
        self.left().saturating_sub(self.budget / 10)
    }

    pub(super) fn wait_starts(&self) {
        self.spent().waiting_since = Some(Instant::now());
    }

    pub(super) fn wait_ends(&self) {
        let mut spent = self.spent();
        if let Some(since) = spent.waiting_since.take() {
            spent.waited += since.elapsed();
        }
    }

    pub(super) fn operation_starts(&self) {
        self.spent().operating_since = Some(Instant::now());
    }

    pub(super) fn operation_ends(&self) {
        let mut spent = self.spent();
        if let Some(since) = spent.operating_since.take() {
            spent.excused += since.elapsed();
        }
    }

    /// Returns once the budget is used up.
    async fn expired(&self) {
        loop {
            let left = self.left();
            if left.is_zero() {
                return;
            }
            tokio::time::sleep(left.max(EPOCH)).await;
        }
    }
}

/// The memory a call's linear memories and tables hold together.
struct Limiter {
    most: u64,
    held: u64,
    /// The most it was asked to hold when it refused to grow, or 0 if it never refused.
    refused_at: u64,
}

impl Limiter {
    fn grow(&mut self, by: usize) -> bool {
        let held = self
            .held
            .saturating_add(u64::try_from(by).unwrap_or(u64::MAX));
        if held > self.most {
            self.refused_at = self.refused_at.max(held);
            return false;
        }
        self.held = held;
        true
    }
}

impl ResourceLimiter for Limiter {
    fn memory_growing(
        &mut self,
        current: usize,
        desired: usize,
        _maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        Ok(self.grow(desired.saturating_sub(current)))
    }

    fn table_growing(
        &mut self,
        current: usize,
        desired: usize,
        _maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        let elements = desired.saturating_sub(current);
        Ok(self.grow(elements.saturating_mul(size_of::<usize>())))
    }
}

/// A clock that stands still, for a plugin not granted one.
struct Stopped;

impl HostWallClock for Stopped {
    fn resolution(&self) -> Duration {
        Duration::from_secs(1)
    }

    fn now(&self) -> Duration {
        Duration::ZERO
    }
}

impl HostMonotonicClock for Stopped {
    fn resolution(&self) -> u64 {
        1
    }

    fn now(&self) -> u64 {
        0
    }
}

struct State {
    wasi: WasiCtx,
    table: ResourceTable,
    limiter: Limiter,
    context: Context,
}

impl WasiView for State {
    fn ctx(&mut self) -> WasiCtxView<'_> {
        WasiCtxView {
            ctx: &mut self.wasi,
            table: &mut self.table,
        }
    }
}

/// An export to call.
pub(super) enum Export {
    Describe,
    Start,
    Event(String),
    Timer(String),
    Decide(String),
    Supply(String),
    Act(String),
    CheckAttachment(String),
}

/// What a call that did not fail gave.
pub(super) enum Output {
    Description(Description),
    /// `start`, `on-event` or `on-timer` ran, and this is what `status` then said.
    Ran(Vec<StatusLine>),
    Decided(Decision),
    Supplied(Supplied),
    /// `act` answered, or refused, and this is what `status` then said.
    Acted(Result<String, String>, Vec<StatusLine>),
    /// `check-attachment` took the value, or refused it for this reason.
    Checked(Result<(), String>),
}

/// What one call used, whether or not it went well.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Usage {
    /// The most memory its linear memories and tables held.
    pub peak_memory_bytes: u64,
    /// Its own time, in milliseconds, rounded up: a call that ran at all took 1.
    pub call_ms: u64,
}

/// Calls `export` in a new instance of `compiled`, and returns what it gave, or why the
/// plugin has failed: it trapped, answered with an error, ran past its time or past its
/// memory. It runs on a thread of its own, so a component that never returns holds up no
/// request.
pub(super) async fn call(
    compiled: Compiled,
    limits: Limits,
    context: Context,
    export: Export,
) -> (Result<Output, String>, Usage) {
    let runtime = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || runtime.block_on(run(compiled, limits, context, export)))
        .await
        .unwrap_or_else(|error| (Err(format!("the call stopped: {error}")), Usage::default()))
}

async fn run(
    compiled: Compiled,
    limits: Limits,
    mut context: Context,
    export: Export,
) -> (Result<Output, String>, Usage) {
    let engine = match ENGINE.as_ref() {
        Ok(engine) => engine,
        Err(why) => return (Err(why.clone()), Usage::default()),
    };
    let stderr = MemoryOutputPipe::new(STDERR_BYTES);
    let mut wasi = WasiCtx::builder();
    wasi.stderr(stderr.clone())
        .allow_tcp(false)
        .allow_udp(false)
        .allow_ip_name_lookup(false);
    if !context.has_clock() {
        wasi.wall_clock(Stopped).monotonic_clock(Stopped);
    }
    let mut table = ResourceTable::new();
    table.set_max_capacity(HELD);
    let meter = Arc::new(Meter::new(limits.call_timeout));
    context.meter(meter.clone());
    let state = State {
        wasi: wasi.build(),
        table,
        limiter: Limiter {
            most: limits.memory_bytes,
            held: 0,
            refused_at: 0,
        },
        context,
    };
    let mut store = Store::new(engine, state);
    store.limiter(|state| &mut state.limiter);
    store.set_epoch_deadline(1);
    let watched = meter.clone();
    store.epoch_deadline_callback(move |_| {
        Ok(if watched.left().is_zero() {
            UpdateDeadline::Interrupt
        } else {
            UpdateDeadline::Continue(1)
        })
    });

    let called = tokio::select! {
        biased;
        called = invoke(engine, &compiled, &mut store, export) => Some(called),
        () = meter.expired() => None,
    };
    let used = meter.used();
    let usage = Usage {
        peak_memory_bytes: store.data().limiter.held,
        call_ms: u64::try_from(used.as_micros().div_ceil(1000)).unwrap_or(u64::MAX),
    };
    // The limits are said first: a component that passed one usually then traps.
    let refused_at = store.data().limiter.refused_at;
    if refused_at > 0 {
        let why = format!(
            "it passed its memory limit of {} bytes by {} bytes",
            limits.memory_bytes,
            refused_at.saturating_sub(limits.memory_bytes)
        );
        return (Err(why), usage);
    }
    let late = || {
        format!(
            "it ran past its time limit of {} ms by {} ms",
            limits.call_timeout.as_millis(),
            used.saturating_sub(limits.call_timeout).as_millis()
        )
    };
    let result = match called {
        None => Err(late()),
        Some(Ok(output)) => output,
        Some(Err(_)) if meter.left().is_zero() => Err(late()),
        Some(Err(error)) => {
            let said = String::from_utf8_lossy(&stderr.contents()).into_owned();
            let said = said.trim();
            let cause = error.root_cause();
            Err(if said.is_empty() {
                format!("it trapped: {cause}")
            } else {
                format!("it trapped: {cause}: {said}")
            })
        }
    };
    (result, usage)
}

/// The outer error is a trap or an instance that could not be made; the inner one is the
/// export's own.
async fn invoke(
    engine: &Engine,
    compiled: &Compiled,
    store: &mut Store<State>,
    export: Export,
) -> wasmtime::Result<Result<Output, String>> {
    let mut linker = Linker::new(engine);
    wasmtime_wasi::p2::add_to_linker_async(&mut linker)?;
    interface::add_to_linker::<_, HasSelf<Context>>(&mut linker, |state: &mut State| {
        &mut state.context
    })?;
    let plugin = Plugin::instantiate_async(&mut *store, &compiled.0, &linker).await?;
    let ran = match export {
        Export::Describe => {
            let description = plugin.call_describe(&mut *store).await?;
            return Ok(Ok(Output::Description(description)));
        }
        Export::Decide(question) => {
            let decided = plugin.call_decide(&mut *store, &question).await?;
            return Ok(decided.map(Output::Decided));
        }
        Export::Supply(question) => {
            let supplied = plugin.call_supply(&mut *store, &question).await?;
            return Ok(supplied.map(Output::Supplied));
        }
        Export::Act(request) => {
            let answer = plugin.call_act(&mut *store, &request).await?;
            let status = plugin.call_status(&mut *store).await?;
            return Ok(Ok(Output::Acted(answer, status)));
        }
        Export::CheckAttachment(request) => {
            let checked = plugin.call_check_attachment(&mut *store, &request).await?;
            return Ok(Ok(Output::Checked(checked)));
        }
        Export::Start => plugin.call_start(&mut *store).await?,
        Export::Event(event) => plugin.call_on_event(&mut *store, &event).await?,
        Export::Timer(name) => plugin.call_on_timer(&mut *store, &name).await?,
    };
    if let Err(why) = ran {
        return Ok(Err(why));
    }
    let status = plugin.call_status(&mut *store).await?;
    Ok(Ok(Output::Ran(status)))
}
