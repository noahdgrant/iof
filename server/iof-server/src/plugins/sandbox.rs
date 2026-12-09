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
    Component::from_binary(engine, bytes)
        .map(Compiled)
        .map_err(|error| format!("not a WebAssembly component: {error:#}"))
}

/// What a call may use, which the operator sets.
#[derive(Debug, Clone, Copy)]
pub(super) struct Limits {
    pub memory_bytes: u64,
    /// The component's own time. What the server's operations take is not counted.
    pub call_timeout: Duration,
}

/// The time a call has used. An operation of the server is not the component's time, so
/// the clock is stopped while one runs.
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
}

impl Meter {
    fn new(budget: Duration) -> Self {
        Self {
            budget,
            spent: Mutex::new(Spent {
                started: Instant::now(),
                excused: Duration::ZERO,
                operating_since: None,
            }),
        }
    }

    fn spent(&self) -> MutexGuard<'_, Spent> {
        // Each use writes whole values, so a panic leaves it whole.
        self.spent.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// How much of the budget is left, which is none once it is used up.
    fn left(&self) -> Duration {
        let spent = self.spent();
        let operating = spent
            .operating_since
            .map_or(Duration::ZERO, |since| since.elapsed());
        let used = spent
            .started
            .elapsed()
            .saturating_sub(spent.excused + operating);
        self.budget.saturating_sub(used)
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
    passed: bool,
}

impl Limiter {
    fn grow(&mut self, by: usize) -> bool {
        let held = self
            .held
            .saturating_add(u64::try_from(by).unwrap_or(u64::MAX));
        if held > self.most {
            self.passed = true;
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
    Act(String),
}

/// What a call that did not fail gave.
pub(super) enum Output {
    Description(Description),
    /// `start`, `on-event` or `on-timer` ran, and this is what `status` then said.
    Ran(Vec<StatusLine>),
    Decided(Decision),
    /// `act` answered, or refused, and this is what `status` then said.
    Acted(Result<String, String>, Vec<StatusLine>),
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
) -> Result<Output, String> {
    let runtime = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || runtime.block_on(run(compiled, limits, context, export)))
        .await
        .map_err(|error| format!("the call stopped: {error}"))?
}

async fn run(
    compiled: Compiled,
    limits: Limits,
    mut context: Context,
    export: Export,
) -> Result<Output, String> {
    let engine = ENGINE.as_ref().map_err(Clone::clone)?;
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
            passed: false,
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
    // The limits are said first: a component that passed one usually then traps.
    if store.data().limiter.passed {
        return Err(format!(
            "it passed its memory limit of {} bytes",
            limits.memory_bytes
        ));
    }
    let late = || {
        format!(
            "it ran past its time limit of {} ms",
            limits.call_timeout.as_millis()
        )
    };
    match called {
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
    }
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
        Export::Act(request) => {
            let answer = plugin.call_act(&mut *store, &request).await?;
            let status = plugin.call_status(&mut *store).await?;
            return Ok(Ok(Output::Acted(answer, status)));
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
