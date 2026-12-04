//! The browser's way into the Rust engine (see docs/RUST_PLAN.md). Build:
//!   cargo build -p recoilsim-wasm --target wasm32-unknown-unknown --release
//!   wasm-bindgen target/wasm32-unknown-unknown/release/recoilsim_wasm.wasm --target web --out-dir <dir>

use recoilsim_core::rng::Generator;
use wasm_bindgen::prelude::*;

/// The engine's version, to tell which build a page loaded.
#[wasm_bindgen]
pub fn engine_version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

/// `np.random.default_rng(seed).random(n)`, seed given as its 32-bit words (least significant
/// first): the same numbers numpy gives, to check the engine's random numbers in the browser.
#[wasm_bindgen]
pub fn numpy_random(seed_words: &[u32], n: usize) -> Vec<f64> {
    let mut g = Generator::from_words(seed_words);
    let mut out = vec![0.0; n];
    g.fill_random(&mut out);
    out
}

/// `np.random.default_rng(seed).integers(low, high, size=n)`.
#[wasm_bindgen]
pub fn numpy_integers(seed_words: &[u32], low: i64, high: i64, n: usize) -> Vec<i64> {
    let mut g = Generator::from_words(seed_words);
    (0..n).map(|_| g.integers(low, high)).collect()
}

use recoilsim_core::api::Engine;
use recoilsim_core::search::{BoxFut, EvalOut, Evaluator, Status, run_search};
use std::cell::RefCell;
use std::rc::Rc;
use recoilsim_core::gamedata::GameData;
use serde_json::{Map, Value};
use std::collections::HashMap;

/// The engine a page's worker keeps: game data loaded once, compiled setups cached.
/// Every call answers with JSON text and sets `code` (200, or the error's HTTP code: 501 means
/// "not in the Rust engine, ask the Python one").
#[wasm_bindgen]
pub struct RustEngine {
    e: Rc<RefCell<Engine>>,
    code: u16,
    k: Option<Vec<u8>>,
}

fn err_json(msg: &str) -> String {
    serde_json::json!({ "error": msg }).to_string()
}

#[wasm_bindgen]
impl RustEngine {
    /// `game`: game_data JSON (unzipped bytes); `models`: models JSON, or empty for none.
    #[wasm_bindgen(constructor)]
    pub fn new(game: &[u8], models: &[u8]) -> Result<RustEngine, JsError> {
        // the memory the data takes (~16x its JSON), in one go: grown bit by bit as it's parsed,
        // loading took ~4 s in node (each growth step costs more the bigger the memory), ~0.2 s so
        reserve((game.len() + models.len()) * 16);
        let raw: Value = serde_json::from_slice(game).map_err(|e| JsError::new(&format!("game data: {e}")))?;
        let models = if models.is_empty() {
            None
        } else {
            Some(serde_json::from_slice(models).map_err(|e| JsError::new(&format!("models: {e}")))?)
        };
        let gd = GameData::from_json(raw, models).map_err(|e| JsError::new(&e))?;
        Ok(RustEngine { e: Rc::new(RefCell::new(Engine::new(gd))), code: 200, k: None })
    }

    /// HTTP code of the last call.
    #[wasm_bindgen(getter)]
    pub fn code(&self) -> u16 {
        self.code
    }

    /// Mix in randomness (for requests that don't give a seed).
    pub fn stir(&mut self, lo: u32, hi: u32) {
        self.e.borrow_mut().stir(((hi as u64) << 32) | lo as u64);
    }

    /// A page request (webapi.handle): method, path, JSON body -> JSON answer.
    pub fn handle(&mut self, method: &str, path: &str, body: &str) -> String {
        let body: Value = if body.trim().is_empty() {
            Value::Object(Map::new())
        } else {
            match serde_json::from_str(body) {
                Ok(v) => v,
                Err(e) => {
                    self.code = 400;
                    return err_json(&format!("bad JSON: {e}"));
                }
            }
        };
        let r = self.e.borrow_mut().handle(method, path, &body);
        match r {
            Ok(v) => {
                self.code = 200;
                v.to_string()
            }
            Err(e) => {
                self.code = e.code;
                err_json(&e.msg)
            }
        }
    }

    /// One search candidate (optimizer._eval_task's args as JSON) -> its result as JSON; a First
    /// STK kill matrix (want_summary) is then in `take_k()`.
    pub fn eval(&mut self, args: &str) -> String {
        self.k = None;
        let args: Value = match serde_json::from_str(args) {
            Ok(v) => v,
            Err(e) => {
                self.code = 400;
                return err_json(&format!("bad JSON: {e}"));
            }
        };
        let r = self.e.borrow_mut().eval_task(&args);
        match r {
            Ok((v, k)) => {
                self.code = 200;
                self.k = k;
                v.to_string()
            }
            Err(e) => {
                self.code = e.code;
                err_json(&e.msg)
            }
        }
    }

    /// The last eval's kill matrix (row-major, one byte per cell), once.
    pub fn take_k(&mut self) -> Option<Vec<u8>> {
        self.k.take()
    }

    /// Edited guns, as GameData.edits_json() gives them: {weapon: [data, animations]}.
    pub fn set_edits(&mut self, edits: &str) -> Result<(), JsError> {
        let v: Value = serde_json::from_str(edits).map_err(|e| JsError::new(&format!("edits: {e}")))?;
        let mut out = HashMap::new();
        if let Value::Object(m) = v {
            for (w, x) in m {
                let data = x.get(0).cloned().unwrap_or(Value::Null);
                let anims = x.get(1).and_then(Value::as_object).cloned().unwrap_or_default();
                out.insert(w, (data, anims));
            }
        }
        self.e.borrow_mut().gd.set_edits(out);
        Ok(())
    }

    /// The guns in the data, sorted.
    pub fn weapons(&self) -> Vec<String> {
        self.e.borrow().gd.weapon_names()
    }
}

/// Grow the memory by `bytes` at once (the allocator keeps it for what comes next). The block is
/// written to, or the compiler drops the allocation altogether.
fn reserve(bytes: usize) {
    let mut v = Vec::<u8>::with_capacity(bytes);
    v.resize(bytes, 0);
    std::hint::black_box(&v);
}

/// Bytes of memory the engine has (WebAssembly memory only grows).
#[wasm_bindgen]
pub fn memory_bytes() -> f64 {
    #[cfg(target_arch = "wasm32")]
    {
        (core::arch::wasm32::memory_size(0) * 65536) as f64
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        0.0
    }
}


/// A best-setup search (optimizer.OptimizeJob) on this engine. `run(evalBatch)` returns a Promise
/// of the result's JSON; `evalBatch(argsJson[])` must return a Promise of one
/// `{code, data, k}` per setup (what `RustEngine.eval` / `take_k` give) and call `item_done()` as
/// each one finishes. `status()` can be read while it runs.
#[wasm_bindgen]
pub struct SearchJob {
    eng: Rc<RefCell<Engine>>,
    status: Rc<RefCell<Status>>,
    req: Value,
}

struct JsEvaluator(js_sys::Function);

impl Evaluator for JsEvaluator {
    fn eval<'a>(&'a self, args: Vec<Value>, _status: Rc<RefCell<Status>>) -> BoxFut<'a, Result<Vec<EvalOut>, String>> {
        let list = js_sys::Array::new();
        for a in &args {
            list.push(&JsValue::from_str(&a.to_string()));
        }
        let called = self.0.call1(&JsValue::NULL, &list);
        Box::pin(async move {
            let p = called.map_err(|e| format!("evalBatch: {e:?}"))?;
            let v = wasm_bindgen_futures::JsFuture::from(js_sys::Promise::from(p)).await.map_err(|e| format!("evalBatch: {e:?}"))?;
            let arr = js_sys::Array::from(&v);
            let mut out = Vec::with_capacity(arr.length() as usize);
            for x in arr.iter() {
                let get = |k: &str| js_sys::Reflect::get(&x, &JsValue::from_str(k)).unwrap_or(JsValue::UNDEFINED);
                let code = get("code").as_f64().unwrap_or(500.0) as u16;
                let data = get("data").as_string().unwrap_or_default();
                if code != 200 {
                    let msg = serde_json::from_str::<Value>(&data).ok().and_then(|j| j.get("error").and_then(Value::as_str).map(str::to_string));
                    return Err(msg.unwrap_or(data));
                }
                let j: Value = serde_json::from_str(&data).map_err(|e| format!("evaluation: {e}"))?;
                let k = get("k");
                let kb = if k.is_undefined() || k.is_null() { None } else { Some(js_sys::Uint8Array::new(&k).to_vec()) };
                out.push(EvalOut::from_json(&j, kb.as_deref())?);
            }
            Ok(out)
        })
    }
}

#[wasm_bindgen]
impl SearchJob {
    #[wasm_bindgen(constructor)]
    pub fn new(engine: &RustEngine, request: &str) -> Result<SearchJob, JsError> {
        let req: Value = serde_json::from_str(request).map_err(|e| JsError::new(&format!("bad JSON: {e}")))?;
        Ok(SearchJob { eng: engine.e.clone(), status: Rc::new(RefCell::new(Status::default())), req })
    }

    /// {progress, stage, evaluated, step_done, step_total} as JSON.
    pub fn status(&self) -> String {
        self.status.borrow().to_json().to_string()
    }

    /// One setup of the current batch is scored.
    pub fn item_done(&self) {
        self.status.borrow_mut().item_done();
    }

    pub fn run(&self, eval_batch: js_sys::Function) -> js_sys::Promise {
        let (eng, status, req) = (self.eng.clone(), self.status.clone(), self.req.clone());
        wasm_bindgen_futures::future_to_promise(async move {
            let ev = JsEvaluator(eval_batch);
            match run_search(eng, &req, &ev, status).await {
                Ok(v) => Ok(JsValue::from_str(&v.to_string())),
                Err(e) => Err(JsValue::from_str(&e)),
            }
        })
    }
}
