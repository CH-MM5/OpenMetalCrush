//! The box an imported extension's `MAIN.JS` runs in (the extension format's section 6.1: openmtm2.github.io
//! `proposals/extension-format.md`).
//!
//! One crate for both games: OpenMetalCrush links it, and OpenMTM2 loads the same code as WebAssembly (`wasm`,
//! `tools/vendor-script-wasm.sh`), so a script gives the same numbers in each. It knows nothing of trucks or races: a
//! caller fills the block of numbers (`slot`), calls a stage and reads the block back.
//!
//! What keeps a script in: the bare language with no clock, no `import` and no host object; a memory limit; a stack
//! limit; and a budget of work for each call, counted by the engine and not by the clock, so a slow computer stops
//! what a fast one stops. A call that fails puts the block's results back as they were given.

use rquickjs::{function::This, qjs, CatchResultExt, CaughtError, Context, Ctx, Function, Module, Object, Persistent, promise::PromiseState, Runtime, TypedArray};
use std::cell::Cell;
use std::rc::Rc;

#[cfg(target_arch = "wasm32")]
mod wasm;

/// The block's places. `BRAKE` to `TORQUE_SCALE` are `beforeDrive`'s to change, `FORCE` to `GRIP_SCALE` are
/// `afterDrive`'s.
pub mod slot {
    pub const WHEEL: usize = 0;
    pub const ON_GROUND: usize = 1;
    pub const DT: usize = 2;
    pub const SPEED: usize = 3;
    pub const FORWARD_SPEED: usize = 4;
    pub const ROAD_SPEED: usize = 5;
    pub const GEAR_RATIO: usize = 6;
    pub const THROTTLE: usize = 7;
    pub const RPM: usize = 8;
    pub const PREVIOUS_SPIN: usize = 9;
    pub const TIRE_RADIUS: usize = 10;
    pub const TRANSFER_RATIO: usize = 11;
    pub const MANUAL_GEARS: usize = 12;
    pub const HANDBRAKE: usize = 13;
    pub const BRAKE: usize = 14;
    pub const TORQUE_RPM: usize = 15;
    pub const TORQUE_SCALE: usize = 16;
    pub const DRIVE: usize = 17;
    pub const DRAG: usize = 18;
    pub const LIMIT: usize = 19;
    pub const FORCE: usize = 20;
    pub const SPIN: usize = 21;
    pub const GRIP_SCALE: usize = 22;
    pub const COUNT: usize = 24;
}

/// The two moments a wheel's hooks are called at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    BeforeDrive,
    AfterDrive,
}

impl Stage {
    /// The results the author may change at this moment.
    fn results(self) -> std::ops::RangeInclusive<usize> {
        match self {
            Stage::BeforeDrive => slot::BRAKE..=slot::TORQUE_SCALE,
            Stage::AfterDrive => slot::FORCE..=slot::GRIP_SCALE,
        }
    }
}

const MEMORY_LIMIT: usize = 32 << 20;
const STACK_LIMIT: usize = 256 << 10;
/// The engine asks once for every 10,000 branches; a wheel hook takes a small part of the first.
const CALL_BUDGET: i64 = 200;
/// A result past this is no force, spin or speed of a truck: counted as an error like one that is not a number.
const LARGEST: f64 = 1e9;
/// An error's text, for the player.
const MESSAGE_CHARS: usize = 160;

/// One extension's running code.
pub struct Script {
    call: Persistent<Function<'static>>,
    settings: Persistent<Function<'static>>,
    block: *mut f64,
    hooks: u8,
    budget: Rc<Cell<i64>>,
    ctx: Context,
    // Dropped last: everything above lives in it.
    _runtime: Runtime,
}

// SAFETY: the runtime, its one context, the handles into it and the budget it shares with its interrupt handler are all
// owned here and never handed out, so they move to another thread together and only one thread uses them at a time.
// `with` tells the engine where the current thread's stack is on every entry.
unsafe impl Send for Script {}

/// Enter the engine from whatever thread this is, with a fresh budget.
fn with<R>(ctx: &Context, budget: &Cell<i64>, f: impl FnOnce(&Ctx<'_>) -> Result<R, String>) -> Result<R, String> {
    budget.set(CALL_BUDGET);
    ctx.with(|c| {
        // SAFETY: the context is alive for the length of this closure.
        unsafe { qjs::JS_UpdateStackTop(qjs::JS_GetRuntime(c.as_raw().as_ptr())) };
        let done = f(&c);
        if budget.get() < 0 { Err("it did not finish in the time it has".into()) } else { done }
    })
}

/// What went wrong, in one line: the author's own message and its line in MAIN.JS.
fn explain(e: CaughtError<'_>) -> String {
    let (text, stack) = match e {
        CaughtError::Exception(x) => (x.message().unwrap_or_default(), x.stack().unwrap_or_default()),
        CaughtError::Value(v) => (v.get::<rquickjs::Coerced<String>>().map(|s| s.0).unwrap_or_default(), String::new()),
        CaughtError::Error(e) => (e.to_string(), String::new()),
    };
    let text: String = text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(MESSAGE_CHARS).collect();
    let text = if text.is_empty() || text == "null" { "unknown error".into() } else { text };
    let line: String = stack.split("MAIN.JS:").nth(1).unwrap_or_default().chars().take_while(char::is_ascii_digit).collect();
    if line.is_empty() { text } else { format!("{text} (MAIN.JS, line {line})") }
}

impl Script {
    /// Start `source`, an extension's MAIN.JS. `seed` starts its `Math.random`.
    pub fn new(source: &str, seed: u32) -> Result<Script, String> {
        let runtime = Runtime::new().map_err(|e| e.to_string())?;
        runtime.set_memory_limit(MEMORY_LIMIT);
        runtime.set_max_stack_size(STACK_LIMIT);
        let budget = Rc::new(Cell::new(CALL_BUDGET));
        let left = budget.clone();
        runtime.set_interrupt_handler(Some(Box::new(move || {
            left.set(left.get() - 1);
            left.get() < 0
        })));
        let ctx = Context::full(&runtime).map_err(|e| e.to_string())?;
        let (call, settings, block, hooks) = with(&ctx, &budget, |c| {
            let array = TypedArray::<f64>::new(c.clone(), vec![0.0; slot::COUNT]).catch(c).map_err(explain)?;
            // The array is the prelude's and is never given to the author, so its memory stays where it is.
            let block = array.arraybuffer().catch(c).map_err(explain)?.as_raw().ok_or("no memory")?.as_ptr() as *mut u8 as *mut f64;
            let make: Function = c.eval(include_str!("prelude.js")).catch(c).map_err(explain)?;
            let api: Object = make.call((array, seed)).catch(c).map_err(explain)?;
            let (module, done) = Module::declare(c.clone(), "MAIN.JS", source).catch(c).map_err(explain)?.eval().catch(c).map_err(explain)?;
            // Not waited for: a module that awaits at its top would need work done between calls, which there is none of.
            match done.state() {
                PromiseState::Resolved => {}
                PromiseState::Rejected => {
                    done.result::<()>().unwrap_or(Ok(())).catch(c).map_err(explain)?;
                    return Err("unknown error".into());
                }
                PromiseState::Pending => return Err("MAIN.JS must not wait at its top level".into()),
            }
            let exported: rquickjs::Value = module.get("default").catch(c).map_err(|_| "MAIN.JS has no default export".to_string())?;
            let take: Function = api.get("use").catch(c).map_err(explain)?;
            let hooks: u8 = take.call((exported,)).catch(c).map_err(explain)?;
            let call: Function = api.get("call").catch(c).map_err(explain)?;
            let settings: Function = api.get("settings").catch(c).map_err(explain)?;
            Ok((Persistent::save(c, call), Persistent::save(c, settings), block, hooks))
        })?;
        Ok(Script { call, settings, block, hooks, budget, ctx, _runtime: runtime })
    }

    /// What `game.settings` holds from now on: a JSON object of values already checked and brought into range.
    pub fn set_settings(&mut self, json: &str) -> Result<(), String> {
        with(&self.ctx, &self.budget, |c| {
            let f = self.settings.clone().restore(c).map_err(|e| e.to_string())?;
            f.call::<_, ()>((json,)).catch(c).map_err(explain)
        })
    }

    /// Whether it has this hook.
    pub fn has(&self, stage: Stage) -> bool {
        self.hooks & if stage == Stage::BeforeDrive { 1 } else { 2 } != 0
    }

    /// The numbers it shares with the caller (`slot`).
    pub fn block(&mut self) -> &mut [f64; slot::COUNT] {
        // SAFETY: `slot::COUNT` floats made in `new`, alive as long as the prelude that holds them, and no script runs
        // while the borrow of `self` lasts.
        unsafe { &mut *self.block.cast() }
    }

    /// Call one hook on what the block holds. On an error the block's results are as they were given, and the caller
    /// should not call this script again.
    pub fn call(&mut self, stage: Stage) -> Result<(), String> {
        let given = *self.block();
        let done = with(&self.ctx, &self.budget, |c| {
            let f = self.call.clone().restore(c).map_err(|e| e.to_string())?;
            f.call::<_, ()>((This(()), stage as i32)).catch(c).map_err(explain)
        })
        .and_then(|()| {
            let block = self.block();
            // `abs() <= LARGEST` is false for NaN too.
            if stage.results().all(|i| block[i].abs() <= LARGEST) { Ok(()) } else { Err("it gave a number that cannot be used".into()) }
        });
        if done.is_err() {
            *self.block() = given;
        }
        done
    }
}

#[cfg(test)]
mod tests;
