//! QuickJS engine driving the Gentle Shell scene kit (MIT, see
//! `assets/scenes/LICENSE`): the scene is JavaScript, the kit records
//! drawing commands into typed-array buffers, and this engine hands one
//! frame at a time to the paint side. The runtime is sandboxed (no
//! files, network, timers or modules), capped in memory, and each frame
//! is cut off by a deadline so a broken scene cannot hang the app.

use rquickjs::{Context, Function, Object, Runtime, TypedArray};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const KIT: &str = include_str!("../../assets/kit.js");
/// Numbers per drawing command in a frame (`op` plus up to 9 arguments).
pub(crate) const STRIDE: usize = 10;
/// How long one frame of the scene may compute.
const FRAME_BUDGET: Duration = Duration::from_millis(250);
/// Memory cap for the whole JS runtime.
const MEMORY_LIMIT: usize = 64 << 20;

pub(crate) struct Engine {
    // `context` before `runtime`: a context must go before its runtime.
    context: Context,
    _runtime: Runtime,
    epoch: Instant,
    /// Milliseconds since `epoch` after which running JS is cut off.
    deadline: Arc<AtomicU64>,
    cell: f32,
}

impl Engine {
    pub(crate) fn new(code: &str, colors: &str, cell: f32) -> Result<Self, String> {
        let runtime = Runtime::new().map_err(|e| e.to_string())?;
        runtime.set_memory_limit(MEMORY_LIMIT);
        runtime.set_max_stack_size(1 << 20);
        let epoch = Instant::now();
        let deadline = Arc::new(AtomicU64::new(u64::MAX));
        let limit = deadline.clone();
        runtime.set_interrupt_handler(Some(Box::new(move || {
            epoch.elapsed().as_millis() as u64 > limit.load(Ordering::Relaxed)
        })));
        let context = Context::full(&runtime).map_err(|e| e.to_string())?;
        let engine = Self {
            context,
            _runtime: runtime,
            epoch,
            deadline,
            cell,
        };
        engine.arm(Duration::from_secs(2));
        engine.context.with(|ctx| -> Result<(), String> {
            ctx.eval::<(), _>(KIT).map_err(|e| js_error(&ctx, e))?;
            // A block, so the scene's own names don't clash with the kit's;
            // opened on the first line so errors name the file's own lines.
            ctx.eval::<(), _>(format!("{{{code}\n}}"))
                .map_err(|e| js_error(&ctx, e))?;
            let api: Object = ctx.globals().get("__api").map_err(|e| e.to_string())?;
            let pick: Function = api.get("pick").map_err(|e| e.to_string())?;
            if !pick.call::<_, bool>(()).map_err(|e| js_error(&ctx, e))? {
                return Err("the scene adds nothing to SCENES".to_string());
            }
            let set_theme: Function = api.get("setTheme").map_err(|e| e.to_string())?;
            let colors = ctx
                .json_parse(colors.to_string())
                .map_err(|e| js_error(&ctx, e))?;
            set_theme
                .call::<_, ()>((colors,))
                .map_err(|e| js_error(&ctx, e))
        })?;
        Ok(engine)
    }

    fn arm(&self, budget: Duration) {
        self.deadline.store(
            (self.epoch.elapsed() + budget).as_millis() as u64,
            Ordering::Relaxed,
        );
    }

    /// The commands and path points for a `size` window at scene time
    /// `time` (seconds). Returns Err on a broken scene; callers keep the
    /// previous engine/frame.
    pub(crate) fn frame(
        &self,
        size: (f32, f32),
        time: f64,
    ) -> Result<(Vec<f64>, Vec<f64>), String> {
        self.arm(FRAME_BUDGET);
        self.context.with(|ctx| {
            let api: Object = ctx.globals().get("__api").map_err(|e| e.to_string())?;
            let frame: Function = api.get("frame").map_err(|e| e.to_string())?;
            let count = frame
                .call::<_, f64>((size.0, size.1, time, self.cell, None::<Vec<f64>>))
                .map_err(|e| js_error(&ctx, e))? as usize;
            let read = |name: &str, len: usize| -> Result<Vec<f64>, String> {
                let get: Function = api.get(name).map_err(|e| e.to_string())?;
                let buffer: TypedArray<f64> = get.call(()).map_err(|e| js_error(&ctx, e))?;
                let bytes = buffer.arraybuffer().map_err(|e| e.to_string())?;
                // SAFETY: no JS runs while `bytes` is borrowed, so nothing
                // can detach or resize the buffer under it; it is copied
                // right away.
                let bytes = unsafe { bytes.as_bytes() }.ok_or("the frame buffer is gone")?;
                let used = (len * 8).min(bytes.len());
                Ok(bytes[..used]
                    .as_chunks::<8>()
                    .0
                    .iter()
                    .map(|b| f64::from_ne_bytes(*b))
                    .collect())
            };
            let pairs: Function = api.get("pointCount").map_err(|e| e.to_string())?;
            let pairs = pairs.call::<_, f64>(()).map_err(|e| js_error(&ctx, e))? as usize;
            Ok((read("out", count * STRIDE)?, read("points", pairs * 2)?))
        })
    }
}

fn js_error(ctx: &rquickjs::Ctx<'_>, err: rquickjs::Error) -> String {
    if let rquickjs::Error::Exception = err {
        let caught = ctx.catch();
        if let Some(exception) = caught.as_exception() {
            return exception.to_string();
        }
        if let Some(text) = caught.as_string().and_then(|s| s.to_string().ok()) {
            return text;
        }
        return "the scene threw".to_string();
    }
    err.to_string()
}
