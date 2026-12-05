"use strict";
let wasm_bindgen = (function(exports) {
    let script_src;
    if (typeof document !== 'undefined' && document.currentScript !== null) {
        script_src = new URL(document.currentScript.src, location.href).toString();
    }

    /**
     * An every-gun job (export.BatchJob: stats or best setups for every gun) on this engine, run like
     * SearchJob: `run(evalBatch)` returns a Promise of the final status' JSON (error included);
     * `status(withTable)` can be read while it runs.
     */
    class BatchJob {
        __destroy_into_raw() {
            const ptr = this.__wbg_ptr;
            this.__wbg_ptr = 0;
            BatchJobFinalization.unregister(this);
            return ptr;
        }
        free() {
            const ptr = this.__destroy_into_raw();
            wasm.__wbg_batchjob_free(ptr, 0);
        }
        /**
         * One setup of the current scoring is done.
         */
        item_done() {
            wasm.batchjob_item_done(this.__wbg_ptr);
        }
        /**
         * @param {RustEngine} engine
         * @param {string} request
         */
        constructor(engine, request) {
            _assertClass(engine, RustEngine);
            const ptr0 = passStringToWasm0(request, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
            const len0 = WASM_VECTOR_LEN;
            const ret = wasm.batchjob_new(engine.__wbg_ptr, ptr0, len0);
            if (ret[2]) {
                throw takeFromExternrefTable0(ret[1]);
            }
            this.__wbg_ptr = ret[0];
            BatchJobFinalization.register(this, this.__wbg_ptr, this);
            return this;
        }
        /**
         * @param {Function} eval_batch
         * @returns {Promise<any>}
         */
        run(eval_batch) {
            const ret = wasm.batchjob_run(this.__wbg_ptr, eval_batch);
            return ret;
        }
        /**
         * BatchJob.status(with_table) as JSON (no id / elapsed: the worker adds them).
         * @param {boolean} with_table
         * @returns {string}
         */
        status(with_table) {
            let deferred1_0;
            let deferred1_1;
            try {
                const ret = wasm.batchjob_status(this.__wbg_ptr, with_table);
                deferred1_0 = ret[0];
                deferred1_1 = ret[1];
                return getStringFromWasm0(ret[0], ret[1]);
            } finally {
                wasm.__wbindgen_free(deferred1_0, deferred1_1, 1);
            }
        }
    }
    if (Symbol.dispose) BatchJob.prototype[Symbol.dispose] = BatchJob.prototype.free;
    exports.BatchJob = BatchJob;

    /**
     * The engine a page's worker keeps: game data loaded once, compiled setups cached.
     * `request` answers every request the page sends (webapi.handle) with the body's bytes and
     * sets `code`, `ctype` and `extra` (more headers, JSON).
     */
    class RustEngine {
        __destroy_into_raw() {
            const ptr = this.__wbg_ptr;
            this.__wbg_ptr = 0;
            RustEngineFinalization.unregister(this);
            return ptr;
        }
        free() {
            const ptr = this.__destroy_into_raw();
            wasm.__wbg_rustengine_free(ptr, 0);
        }
        /**
         * HTTP code of the last call.
         * @returns {number}
         */
        get code() {
            const ret = wasm.rustengine_code(this.__wbg_ptr);
            return ret;
        }
        /**
         * Content type of the last request's answer.
         * @returns {string}
         */
        get ctype() {
            let deferred1_0;
            let deferred1_1;
            try {
                const ret = wasm.rustengine_ctype(this.__wbg_ptr);
                deferred1_0 = ret[0];
                deferred1_1 = ret[1];
                return getStringFromWasm0(ret[0], ret[1]);
            } finally {
                wasm.__wbindgen_free(deferred1_0, deferred1_1, 1);
            }
        }
        /**
         * One search candidate (optimizer._eval_task's args as JSON) -> its result as JSON; a First
         * STK kill matrix (want_summary) is then in `take_k()`.
         * @param {string} args
         * @returns {string}
         */
        eval(args) {
            let deferred2_0;
            let deferred2_1;
            try {
                const ptr0 = passStringToWasm0(args, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
                const len0 = WASM_VECTOR_LEN;
                const ret = wasm.rustengine_eval(this.__wbg_ptr, ptr0, len0);
                deferred2_0 = ret[0];
                deferred2_1 = ret[1];
                return getStringFromWasm0(ret[0], ret[1]);
            } finally {
                wasm.__wbindgen_free(deferred2_0, deferred2_1, 1);
            }
        }
        /**
         * More headers of the last request's answer (a download's file name...), as JSON.
         * @returns {string}
         */
        get extra() {
            let deferred1_0;
            let deferred1_1;
            try {
                const ret = wasm.rustengine_extra(this.__wbg_ptr);
                deferred1_0 = ret[0];
                deferred1_1 = ret[1];
                return getStringFromWasm0(ret[0], ret[1]);
            } finally {
                wasm.__wbindgen_free(deferred1_0, deferred1_1, 1);
            }
        }
        /**
         * A POST request with a JSON body -> JSON text (`request` for scripts and checks).
         * @param {string} method
         * @param {string} path
         * @param {string} body
         * @returns {string}
         */
        handle(method, path, body) {
            let deferred4_0;
            let deferred4_1;
            try {
                let ptr0, len0, ptr1, len1, ptr2, len2;
                try {
                    ptr0 = passStringToWasm0(method, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
                    len0 = WASM_VECTOR_LEN;
                    ptr1 = passStringToWasm0(path, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
                    len1 = WASM_VECTOR_LEN;
                    ptr2 = passStringToWasm0(body, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
                    len2 = WASM_VECTOR_LEN;
                } catch (e) {
                    if (ptr2) { wasm.__wbindgen_free(ptr2, len2 * 1, 1); }
                    if (ptr1) { wasm.__wbindgen_free(ptr1, len1 * 1, 1); }
                    if (ptr0) { wasm.__wbindgen_free(ptr0, len0 * 1, 1); }
                    throw e;
                }
                const ret = wasm.rustengine_handle(this.__wbg_ptr, ptr0, len0, ptr1, len1, ptr2, len2);
                deferred4_0 = ret[0];
                deferred4_1 = ret[1];
                return getStringFromWasm0(ret[0], ret[1]);
            } finally {
                wasm.__wbindgen_free(deferred4_0, deferred4_1, 1);
            }
        }
        /**
         * The Kill ranges page's tables of this data (killprofiles::build), as JSON. For an engine
         * of its own (the game's guns, no edits): the setups compiled meanwhile leave its cache.
         * @param {string} source
         * @returns {string}
         */
        kill_profiles(source) {
            let deferred2_0;
            let deferred2_1;
            try {
                const ptr0 = passStringToWasm0(source, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
                const len0 = WASM_VECTOR_LEN;
                const ret = wasm.rustengine_kill_profiles(this.__wbg_ptr, ptr0, len0);
                deferred2_0 = ret[0];
                deferred2_1 = ret[1];
                return getStringFromWasm0(ret[0], ret[1]);
            } finally {
                wasm.__wbindgen_free(deferred2_0, deferred2_1, 1);
            }
        }
        /**
         * `game`: game_data JSON (unzipped bytes); `models`: models JSON, or empty for none.
         * @param {Uint8Array | number[]} game
         * @param {Uint8Array | number[]} models
         */
        constructor(game, models) {
            let ptr0, len0, ptr1, len1;
            try {
                ptr0 = passArray8ToWasm0(game, wasm.__wbindgen_malloc);
                len0 = WASM_VECTOR_LEN;
                ptr1 = passArray8ToWasm0(models, wasm.__wbindgen_malloc);
                len1 = WASM_VECTOR_LEN;
            } catch (e) {
                if (ptr1) { wasm.__wbindgen_free(ptr1, len1 * 1, 1); }
                if (ptr0) { wasm.__wbindgen_free(ptr0, len0 * 1, 1); }
                throw e;
            }
            const ret = wasm.rustengine_new(ptr0, len0, ptr1, len1);
            if (ret[2]) {
                throw takeFromExternrefTable0(ret[1]);
            }
            this.__wbg_ptr = ret[0];
            RustEngineFinalization.register(this, this.__wbg_ptr, this);
            return this;
        }
        /**
         * A page request (webapi.handle): method, path, the query string's values as JSON, the
         * body's bytes -> the answer's bytes.
         * @param {string} method
         * @param {string} path
         * @param {string} query
         * @param {Uint8Array | number[]} raw
         * @returns {Uint8Array}
         */
        request(method, path, query, raw) {
            let ptr0, len0, ptr1, len1, ptr2, len2, ptr3, len3;
            try {
                ptr0 = passStringToWasm0(method, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
                len0 = WASM_VECTOR_LEN;
                ptr1 = passStringToWasm0(path, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
                len1 = WASM_VECTOR_LEN;
                ptr2 = passStringToWasm0(query, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
                len2 = WASM_VECTOR_LEN;
                ptr3 = passArray8ToWasm0(raw, wasm.__wbindgen_malloc);
                len3 = WASM_VECTOR_LEN;
            } catch (e) {
                if (ptr3) { wasm.__wbindgen_free(ptr3, len3 * 1, 1); }
                if (ptr2) { wasm.__wbindgen_free(ptr2, len2 * 1, 1); }
                if (ptr1) { wasm.__wbindgen_free(ptr1, len1 * 1, 1); }
                if (ptr0) { wasm.__wbindgen_free(ptr0, len0 * 1, 1); }
                throw e;
            }
            const ret = wasm.rustengine_request(this.__wbg_ptr, ptr0, len0, ptr1, len1, ptr2, len2, ptr3, len3);
            var v5 = getArrayU8FromWasm0(ret[0], ret[1]).slice();
            wasm.__wbindgen_free(ret[0], ret[1] * 1, 1);
            return v5;
        }
        /**
         * What /api/catalog says about the app around the engine (source, sources, source_locked,
         * version), as JSON.
         * @param {string} host
         */
        set_host(host) {
            const ptr0 = passStringToWasm0(host, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
            const len0 = WASM_VECTOR_LEN;
            const ret = wasm.rustengine_set_host(this.__wbg_ptr, ptr0, len0);
            if (ret[1]) {
                throw takeFromExternrefTable0(ret[0]);
            }
        }
        /**
         * Mix in randomness (for requests that don't give a seed).
         * @param {number} lo
         * @param {number} hi
         */
        stir(lo, hi) {
            wasm.rustengine_stir(this.__wbg_ptr, lo, hi);
        }
        /**
         * The last eval's kill matrix (row-major, one byte per cell), once.
         * @returns {Uint8Array | undefined}
         */
        take_k() {
            const ret = wasm.rustengine_take_k(this.__wbg_ptr);
            let v1;
            if (ret[0] !== 0) {
                v1 = getArrayU8FromWasm0(ret[0], ret[1]).slice();
                wasm.__wbindgen_free(ret[0], ret[1] * 1, 1);
            }
            return v1;
        }
        /**
         * The guns in the data, sorted.
         * @returns {string[]}
         */
        weapons() {
            const ret = wasm.rustengine_weapons(this.__wbg_ptr);
            var v1 = getArrayJsValueFromWasm0(ret[0], ret[1]);
            wasm.__wbindgen_free(ret[0], ret[1] * 4, 4);
            return v1;
        }
    }
    if (Symbol.dispose) RustEngine.prototype[Symbol.dispose] = RustEngine.prototype.free;
    exports.RustEngine = RustEngine;

    /**
     * A best-setup search (optimizer.OptimizeJob) on this engine. `run(evalBatch)` returns a Promise
     * of the result's JSON; `evalBatch(argsJson[])` must return a Promise of one
     * `{code, data, k}` per setup (what `RustEngine.eval` / `take_k` give) and call `item_done()` as
     * each one finishes. `status()` can be read while it runs.
     */
    class SearchJob {
        __destroy_into_raw() {
            const ptr = this.__wbg_ptr;
            this.__wbg_ptr = 0;
            SearchJobFinalization.unregister(this);
            return ptr;
        }
        free() {
            const ptr = this.__destroy_into_raw();
            wasm.__wbg_searchjob_free(ptr, 0);
        }
        /**
         * One setup of the current batch is scored.
         */
        item_done() {
            wasm.searchjob_item_done(this.__wbg_ptr);
        }
        /**
         * @param {RustEngine} engine
         * @param {string} request
         */
        constructor(engine, request) {
            _assertClass(engine, RustEngine);
            const ptr0 = passStringToWasm0(request, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
            const len0 = WASM_VECTOR_LEN;
            const ret = wasm.searchjob_new(engine.__wbg_ptr, ptr0, len0);
            if (ret[2]) {
                throw takeFromExternrefTable0(ret[1]);
            }
            this.__wbg_ptr = ret[0];
            SearchJobFinalization.register(this, this.__wbg_ptr, this);
            return this;
        }
        /**
         * @param {Function} eval_batch
         * @returns {Promise<any>}
         */
        run(eval_batch) {
            const ret = wasm.searchjob_run(this.__wbg_ptr, eval_batch);
            return ret;
        }
        /**
         * {progress, stage, evaluated, step_done, step_total} as JSON.
         * @returns {string}
         */
        status() {
            let deferred1_0;
            let deferred1_1;
            try {
                const ret = wasm.searchjob_status(this.__wbg_ptr);
                deferred1_0 = ret[0];
                deferred1_1 = ret[1];
                return getStringFromWasm0(ret[0], ret[1]);
            } finally {
                wasm.__wbindgen_free(deferred1_0, deferred1_1, 1);
            }
        }
    }
    if (Symbol.dispose) SearchJob.prototype[Symbol.dispose] = SearchJob.prototype.free;
    exports.SearchJob = SearchJob;

    /**
     * The changelog between two versions of the game data (unzipped game_data JSON, old then new),
     * as JSON (diff::changelog).
     * @param {Uint8Array | number[]} old
     * @param {Uint8Array | number[]} _new
     * @returns {string}
     */
    function changelog(old, _new) {
        let deferred4_0;
        let deferred4_1;
        try {
            let ptr0, len0, ptr1, len1;
            try {
                ptr0 = passArray8ToWasm0(old, wasm.__wbindgen_malloc);
                len0 = WASM_VECTOR_LEN;
                ptr1 = passArray8ToWasm0(_new, wasm.__wbindgen_malloc);
                len1 = WASM_VECTOR_LEN;
            } catch (e) {
                if (ptr1) { wasm.__wbindgen_free(ptr1, len1 * 1, 1); }
                if (ptr0) { wasm.__wbindgen_free(ptr0, len0 * 1, 1); }
                throw e;
            }
            const ret = wasm.changelog(ptr0, len0, ptr1, len1);
            var ptr3 = ret[0];
            var len3 = ret[1];
            if (ret[3]) {
                ptr3 = 0; len3 = 0;
                throw takeFromExternrefTable0(ret[2]);
            }
            deferred4_0 = ptr3;
            deferred4_1 = len3;
            return getStringFromWasm0(ptr3, len3);
        } finally {
            wasm.__wbindgen_free(deferred4_0, deferred4_1, 1);
        }
    }
    exports.changelog = changelog;

    /**
     * The engine's version, to tell which build a page loaded.
     * @returns {string}
     */
    function engine_version() {
        let deferred1_0;
        let deferred1_1;
        try {
            const ret = wasm.engine_version();
            deferred1_0 = ret[0];
            deferred1_1 = ret[1];
            return getStringFromWasm0(ret[0], ret[1]);
        } finally {
            wasm.__wbindgen_free(deferred1_0, deferred1_1, 1);
        }
    }
    exports.engine_version = engine_version;

    /**
     * Bytes of memory the engine has (WebAssembly memory only grows).
     * @returns {number}
     */
    function memory_bytes() {
        const ret = wasm.memory_bytes();
        return ret;
    }
    exports.memory_bytes = memory_bytes;

    /**
     * `np.random.default_rng(seed).integers(low, high, size=n)`.
     * @param {Uint32Array | number[]} seed_words
     * @param {bigint} low
     * @param {bigint} high
     * @param {number} n
     * @returns {BigInt64Array}
     */
    function numpy_integers(seed_words, low, high, n) {
        const val2 = BigInt.asIntN(64, low);
        const val3 = BigInt.asIntN(64, high);
        const val4 = +n;
        const ptr0 = passArray32ToWasm0(seed_words, wasm.__wbindgen_malloc);
        const len0 = WASM_VECTOR_LEN;
        const ret = wasm.numpy_integers(ptr0, len0, val2, val3, val4);
        var v5 = getArrayI64FromWasm0(ret[0], ret[1]).slice();
        wasm.__wbindgen_free(ret[0], ret[1] * 8, 8);
        return v5;
    }
    exports.numpy_integers = numpy_integers;

    /**
     * `np.random.default_rng(seed).random(n)`, seed given as its 32-bit words (least significant
     * first): the same numbers numpy gives, to check the engine's random numbers in the browser.
     * @param {Uint32Array | number[]} seed_words
     * @param {number} n
     * @returns {Float64Array}
     */
    function numpy_random(seed_words, n) {
        const val2 = +n;
        const ptr0 = passArray32ToWasm0(seed_words, wasm.__wbindgen_malloc);
        const len0 = WASM_VECTOR_LEN;
        const ret = wasm.numpy_random(ptr0, len0, val2);
        var v3 = getArrayF64FromWasm0(ret[0], ret[1]).slice();
        wasm.__wbindgen_free(ret[0], ret[1] * 8, 8);
        return v3;
    }
    exports.numpy_random = numpy_random;
    function __wbg_get_imports() {
        const import0 = {
            __proto__: null,
            __wbg_Error_208446807d0d1e30: function(arg0, arg1) {
                const ret = Error(getStringFromWasm0(arg0, arg1));
                return ret;
            },
            __wbg___wbindgen_debug_string_f249a2a76caa9a55: function(arg0, arg1) {
                const ret = debugString(arg1);
                const ptr1 = passStringToWasm0(ret, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
                const len1 = WASM_VECTOR_LEN;
                getDataViewMemory0().setInt32((arg0 >>> 0) + 4 * 1, len1, true);
                getDataViewMemory0().setInt32((arg0 >>> 0) + 4 * 0, ptr1, true);
            },
            __wbg___wbindgen_is_function_741ff2bb612836f5: function(arg0) {
                const ret = typeof(arg0) === 'function';
                return ret;
            },
            __wbg___wbindgen_is_null_c22311b1cc228e3a: function(arg0) {
                const ret = arg0 === null;
                return ret;
            },
            __wbg___wbindgen_is_undefined_be5b34249ff1fc15: function(arg0) {
                const ret = arg0 === undefined;
                return ret;
            },
            __wbg___wbindgen_number_get_934b640d0889af78: function(arg0, arg1) {
                const obj = arg1;
                const ret = typeof(obj) === 'number' ? obj : undefined;
                getDataViewMemory0().setFloat64((arg0 >>> 0) + 8 * 1, isLikeNone(ret) ? 0 : ret, true);
                getDataViewMemory0().setInt32((arg0 >>> 0) + 4 * 0, !isLikeNone(ret), true);
            },
            __wbg___wbindgen_string_get_7ce8eee7fd327545: function(arg0, arg1) {
                const obj = arg1;
                const ret = typeof(obj) === 'string' ? obj : undefined;
                var ptr1 = isLikeNone(ret) ? 0 : passStringToWasm0(ret, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
                var len1 = WASM_VECTOR_LEN;
                getDataViewMemory0().setInt32((arg0 >>> 0) + 4 * 1, len1, true);
                getDataViewMemory0().setInt32((arg0 >>> 0) + 4 * 0, ptr1, true);
            },
            __wbg___wbindgen_throw_4c88d8bf264fd984: function(arg0, arg1) {
                throw new Error(getStringFromWasm0(arg0, arg1));
            },
            __wbg__wbg_cb_unref_09736879a3f67559: function(arg0) {
                arg0._wbg_cb_unref();
            },
            __wbg_call_a410eb4b59ed5965: function() { return handleError(function (arg0, arg1, arg2) {
                const ret = arg0.call(arg1, arg2);
                return ret;
            }, arguments); },
            __wbg_from_eac91875c8a5ffa4: function(arg0) {
                const ret = Array.from(arg0);
                return ret;
            },
            __wbg_get_2080c49015e35254: function() { return handleError(function (arg0, arg1) {
                const ret = Reflect.get(arg0, arg1);
                return ret;
            }, arguments); },
            __wbg_get_unchecked_e6325ad374eff861: function(arg0, arg1) {
                const ret = arg0[arg1 >>> 0];
                return ret;
            },
            __wbg_length_186163212ffe79c3: function(arg0) {
                const ret = arg0.length;
                return ret;
            },
            __wbg_length_b03a0fabb109b1e9: function(arg0) {
                const ret = arg0.length;
                return ret;
            },
            __wbg_new_13de428334042d26: function(arg0) {
                const ret = new Uint8Array(arg0);
                return ret;
            },
            __wbg_new_37eb45aaf5eeb820: function() {
                const ret = new Array();
                return ret;
            },
            __wbg_new_typed_e09da9dae6ee5935: function(arg0, arg1) {
                try {
                    var state0 = {a: arg0, b: arg1};
                    var cb0 = (arg0, arg1) => {
                        const a = state0.a;
                        state0.a = 0;
                        try {
                            return wasm_bindgen_774a9034ecdbfba7___convert__closures_____invoke___js_sys_c7615ba3bc0756f0___Function_fn_wasm_bindgen_774a9034ecdbfba7___JsValue_____wasm_bindgen_774a9034ecdbfba7___sys__Undefined___js_sys_c7615ba3bc0756f0___Function_fn_wasm_bindgen_774a9034ecdbfba7___JsValue_____wasm_bindgen_774a9034ecdbfba7___sys__Undefined_______true_(a, state0.b, arg0, arg1);
                        } finally {
                            state0.a = a;
                        }
                    };
                    const ret = new Promise(cb0);
                    return ret;
                } finally {
                    state0.a = 0;
                }
            },
            __wbg_prototypesetcall_13162965d1fe7aa3: function(arg0, arg1, arg2) {
                Uint8Array.prototype.set.call(getArrayU8FromWasm0(arg0, arg1), arg2);
            },
            __wbg_push_c9f4893fc209f768: function(arg0, arg1) {
                const ret = arg0.push(arg1);
                return ret;
            },
            __wbg_queueMicrotask_1e8503a8a690f0a3: function(arg0) {
                const ret = arg0.queueMicrotask;
                return ret;
            },
            __wbg_queueMicrotask_4a1a4d8dd332373b: function(arg0) {
                queueMicrotask(arg0);
            },
            __wbg_resolve_dbf78ab4942478b0: function(arg0) {
                const ret = Promise.resolve(arg0);
                return ret;
            },
            __wbg_static_accessor_GLOBAL_THIS_003ee833af9699fc: function() {
                const ret = typeof globalThis === 'undefined' ? undefined : globalThis;
                return isLikeNone(ret) ? 0 : addToExternrefTable0(ret);
            },
            __wbg_static_accessor_GLOBAL_e4293fb22cbe77da: function() {
                const ret = typeof global === 'undefined' ? undefined : global;
                return isLikeNone(ret) ? 0 : addToExternrefTable0(ret);
            },
            __wbg_static_accessor_SELF_53bb20457401453d: function() {
                const ret = typeof self === 'undefined' ? undefined : self;
                return isLikeNone(ret) ? 0 : addToExternrefTable0(ret);
            },
            __wbg_static_accessor_WINDOW_b5e0810bfecb7feb: function() {
                const ret = typeof window === 'undefined' ? undefined : window;
                return isLikeNone(ret) ? 0 : addToExternrefTable0(ret);
            },
            __wbg_then_656f253a5dd7d8ea: function(arg0, arg1, arg2) {
                const ret = arg0.then(arg1, arg2);
                return ret;
            },
            __wbg_then_e3f7f2d365708be8: function(arg0, arg1) {
                const ret = arg0.then(arg1);
                return ret;
            },
            __wbindgen_generic_0000000000000001: function(arg0, arg1) {
                // Cast intrinsic for `Closure(Closure { owned: true, function: Function { arguments: [Externref], shim_idx: 35, ret: Result(Unit), inner_ret: Some(Result(Unit)) }, mutable: true }) -> Externref`.
                const ret = makeMutClosure(arg0, arg1, wasm_bindgen_774a9034ecdbfba7___convert__closures_____invoke___wasm_bindgen_774a9034ecdbfba7___JsValue__core_6a51abefd5362b2___result__Result_____wasm_bindgen_774a9034ecdbfba7___JsError___true_);
                return ret;
            },
            __wbindgen_generic_0000000000000002: function(arg0, arg1) {
                // Cast intrinsic for `Ref(String) -> Externref`.
                const ret = getStringFromWasm0(arg0, arg1);
                return ret;
            },
            __wbindgen_init_externref_table: function() {
                const table = wasm.__wbindgen_externrefs;
                table.set(0, undefined);
                table.set(1024, undefined);
                table.set(1025, null);
                table.set(1026, true);
                table.set(1027, false);
            },
        };
        return {
            __proto__: null,
            "./recoilsim_wasm_bg.js": import0,
        };
    }

    function wasm_bindgen_774a9034ecdbfba7___convert__closures_____invoke___wasm_bindgen_774a9034ecdbfba7___JsValue__core_6a51abefd5362b2___result__Result_____wasm_bindgen_774a9034ecdbfba7___JsError___true_(arg0, arg1, arg2) {
        const ret = wasm.wasm_bindgen_774a9034ecdbfba7___convert__closures_____invoke___wasm_bindgen_774a9034ecdbfba7___JsValue__core_6a51abefd5362b2___result__Result_____wasm_bindgen_774a9034ecdbfba7___JsError___true_(arg0, arg1, arg2);
        if (ret[1]) {
            throw takeFromExternrefTable0(ret[0]);
        }
    }

    function wasm_bindgen_774a9034ecdbfba7___convert__closures_____invoke___js_sys_c7615ba3bc0756f0___Function_fn_wasm_bindgen_774a9034ecdbfba7___JsValue_____wasm_bindgen_774a9034ecdbfba7___sys__Undefined___js_sys_c7615ba3bc0756f0___Function_fn_wasm_bindgen_774a9034ecdbfba7___JsValue_____wasm_bindgen_774a9034ecdbfba7___sys__Undefined_______true_(arg0, arg1, arg2, arg3) {
        wasm.wasm_bindgen_774a9034ecdbfba7___convert__closures_____invoke___js_sys_c7615ba3bc0756f0___Function_fn_wasm_bindgen_774a9034ecdbfba7___JsValue_____wasm_bindgen_774a9034ecdbfba7___sys__Undefined___js_sys_c7615ba3bc0756f0___Function_fn_wasm_bindgen_774a9034ecdbfba7___JsValue_____wasm_bindgen_774a9034ecdbfba7___sys__Undefined_______true_(arg0, arg1, arg2, arg3);
    }

    const BatchJobFinalization = (typeof FinalizationRegistry === 'undefined')
        ? { register: () => {}, unregister: () => {} }
        : new FinalizationRegistry(ptr => wasm.__wbg_batchjob_free(ptr, 1));
    const RustEngineFinalization = (typeof FinalizationRegistry === 'undefined')
        ? { register: () => {}, unregister: () => {} }
        : new FinalizationRegistry(ptr => wasm.__wbg_rustengine_free(ptr, 1));
    const SearchJobFinalization = (typeof FinalizationRegistry === 'undefined')
        ? { register: () => {}, unregister: () => {} }
        : new FinalizationRegistry(ptr => wasm.__wbg_searchjob_free(ptr, 1));

    function addToExternrefTable0(obj) {
        const idx = wasm.__externref_table_alloc();
        wasm.__wbindgen_externrefs.set(idx, obj);
        return idx;
    }

    function _assertClass(instance, klass) {
        if (!(instance instanceof klass)) {
            throw new Error(`expected instance of ${klass.name}`);
        }
    }

    const CLOSURE_DTORS = (typeof FinalizationRegistry === 'undefined')
        ? { register: () => {}, unregister: () => {} }
        : new FinalizationRegistry(state => wasm.__wbindgen_destroy_closure(state.a, state.b));

    function debugString(val) {
        switch (typeof val) {
            // primitive types
            case 'number':
            case 'boolean':
            case 'undefined':
            return `${val}`;
            case 'string':
            return JSON.stringify(val);
            case 'bigint':
            return `${val}n`;
            case 'symbol':
            return val.description !== undefined
                ? `Symbol(${val.description})`
                : 'Symbol';
            case 'function':
            return typeof val.name === 'string' && val.name !== ''
                ? `Function(${val.name})`
                : 'Function';
            case 'object': {
                if (val === null) {
                    return 'null';
                }
                // objects
                if (Array.isArray(val)) {
                    return '[' + Array.from(val, debugString).join(', ') + ']';
                }
                // errors
                if (val instanceof Error) {
                    return `${val.name}: ${val.message}\n${val.stack}`;
                }

                const toStringOutput = toString.call(val);
                // Test for built-in
                const className = /\[object ([^\]]+)\]/.exec(toStringOutput)?.[1];

                // Failed to match the standard '[object ClassName]'
                if (className === undefined) {
                    return toStringOutput;
                }
                if (className === 'Object') {
                    // we're a user defined class or Object
                    // JSON.stringify avoids problems with cycles, and is generally much
                    // easier than looping through ownProperties of `val`.
                    try {
                        return 'Object(' + JSON.stringify(val) + ')';
                    } catch (_) {
                        return 'Object';
                    }
                }
                // TODO we could test for more things here, like `Set`s and `Map`s.
                return className;
            }
            // Per MDN: 'This list of values is exhaustive.'
            // https://developer.mozilla.org/en-US/docs/Web/JavaScript/Reference/Operators/typeof#description
        }
    }

    function getArrayF64FromWasm0(ptr, len) {
        ptr = ptr >>> 0;
        return getFloat64ArrayMemory0().subarray(ptr / 8, ptr / 8 + len);
    }

    function getArrayI64FromWasm0(ptr, len) {
        ptr = ptr >>> 0;
        return getBigInt64ArrayMemory0().subarray(ptr / 8, ptr / 8 + len);
    }

    function getArrayJsValueFromWasm0(ptr, len) {
        ptr = ptr >>> 0;
        const mem = getDataViewMemory0();
        const result = [];
        for (let i = ptr; i < ptr + 4 * len; i += 4) {
            result.push(wasm.__wbindgen_externrefs.get(mem.getUint32(i, true)));
        }
        wasm.__externref_drop_slice(ptr, len);
        return result;
    }

    function getArrayU8FromWasm0(ptr, len) {
        ptr = ptr >>> 0;
        return getUint8ArrayMemory0().subarray(ptr / 1, ptr / 1 + len);
    }

    let cachedBigInt64ArrayMemory0 = null;
    function getBigInt64ArrayMemory0() {
        if (cachedBigInt64ArrayMemory0 === null || cachedBigInt64ArrayMemory0.byteLength === 0) {
            cachedBigInt64ArrayMemory0 = new BigInt64Array(wasm.memory.buffer);
        }
        return cachedBigInt64ArrayMemory0;
    }

    let cachedDataViewMemory0 = null;
    function getDataViewMemory0() {
        if (cachedDataViewMemory0 === null || cachedDataViewMemory0.buffer.detached === true || (cachedDataViewMemory0.buffer.detached === undefined && cachedDataViewMemory0.buffer !== wasm.memory.buffer)) {
            cachedDataViewMemory0 = new DataView(wasm.memory.buffer);
        }
        return cachedDataViewMemory0;
    }

    let cachedFloat64ArrayMemory0 = null;
    function getFloat64ArrayMemory0() {
        if (cachedFloat64ArrayMemory0 === null || cachedFloat64ArrayMemory0.byteLength === 0) {
            cachedFloat64ArrayMemory0 = new Float64Array(wasm.memory.buffer);
        }
        return cachedFloat64ArrayMemory0;
    }

    function getStringFromWasm0(ptr, len) {
        ptr = ptr >>> 0;
        return decodeText(getUint8ArrayMemory0().subarray(ptr, ptr + len));
    }

    let cachedUint32ArrayMemory0 = null;
    function getUint32ArrayMemory0() {
        if (cachedUint32ArrayMemory0 === null || cachedUint32ArrayMemory0.byteLength === 0) {
            cachedUint32ArrayMemory0 = new Uint32Array(wasm.memory.buffer);
        }
        return cachedUint32ArrayMemory0;
    }

    let cachedUint8ArrayMemory0 = null;
    function getUint8ArrayMemory0() {
        if (cachedUint8ArrayMemory0 === null || cachedUint8ArrayMemory0.byteLength === 0) {
            cachedUint8ArrayMemory0 = new Uint8Array(wasm.memory.buffer);
        }
        return cachedUint8ArrayMemory0;
    }

    function handleError(f, args) {
        try {
            return f.apply(this, args);
        } catch (e) {
            const idx = addToExternrefTable0(e);
            wasm.__wbindgen_exn_store(idx);
        }
    }

    function isLikeNone(x) {
        return x === undefined || x === null;
    }

    function makeMutClosure(arg0, arg1, f) {
        const state = { a: arg0, b: arg1, cnt: 1 };
        const real = (...args) => {

            // First up with a closure we increment the internal reference
            // count. This ensures that the Rust closure environment won't
            // be deallocated while we're invoking it.
            state.cnt++;
            const a = state.a;
            state.a = 0;
            try {
                return f(a, state.b, ...args);
            } finally {
                state.a = a;
                real._wbg_cb_unref();
            }
        };
        real._wbg_cb_unref = () => {
            if (--state.cnt === 0) {
                wasm.__wbindgen_destroy_closure(state.a, state.b);
                state.a = 0;
                CLOSURE_DTORS.unregister(state);
            }
        };
        CLOSURE_DTORS.register(real, state, state);
        return real;
    }

    function passArray32ToWasm0(arg, malloc) {
        const ptr = malloc(arg.length * 4, 4) >>> 0;
        getUint32ArrayMemory0().set(arg, ptr / 4);
        WASM_VECTOR_LEN = arg.length;
        return ptr;
    }

    function passArray8ToWasm0(arg, malloc) {
        const ptr = malloc(arg.length * 1, 1) >>> 0;
        getUint8ArrayMemory0().set(arg, ptr / 1);
        WASM_VECTOR_LEN = arg.length;
        return ptr;
    }

    function passStringToWasm0(arg, malloc, realloc) {
        if (realloc === undefined) {
            const buf = cachedTextEncoder.encode(arg);
            const ptr = malloc(buf.length, 1) >>> 0;
            getUint8ArrayMemory0().subarray(ptr, ptr + buf.length).set(buf);
            WASM_VECTOR_LEN = buf.length;
            return ptr;
        }

        let len = arg.length;
        let ptr = malloc(len, 1) >>> 0;

        const mem = getUint8ArrayMemory0();

        let offset = 0;

        for (; offset < len; offset++) {
            const code = arg.charCodeAt(offset);
            if (code > 0x7F) break;
            mem[ptr + offset] = code;
        }
        if (offset !== len) {
            if (offset !== 0) {
                arg = arg.slice(offset);
            }
            ptr = realloc(ptr, len, len = offset + arg.length * 3, 1) >>> 0;
            const view = getUint8ArrayMemory0().subarray(ptr + offset, ptr + len);
            const ret = cachedTextEncoder.encodeInto(arg, view);

            offset += ret.written;
            ptr = realloc(ptr, len, offset, 1) >>> 0;
        }

        WASM_VECTOR_LEN = offset;
        return ptr;
    }

    function takeFromExternrefTable0(idx) {
        const value = wasm.__wbindgen_externrefs.get(idx);
        wasm.__externref_table_dealloc(idx);
        return value;
    }

    let cachedTextDecoder = new TextDecoder('utf-8', { ignoreBOM: true });
    cachedTextDecoder.decode();
    function decodeText(bytes) {
        return cachedTextDecoder.decode(bytes);
    }

    const cachedTextEncoder = new TextEncoder();

    if (!('encodeInto' in cachedTextEncoder)) {
        cachedTextEncoder.encodeInto = function (arg, view) {
            const buf = cachedTextEncoder.encode(arg);
            view.set(buf);
            return {
                read: arg.length,
                written: buf.length
            };
        };
    }

    let WASM_VECTOR_LEN = 0;

    let wasmModule, wasmInstance, wasm;
    function __wbg_finalize_init(instance, module) {
        wasmInstance = instance;
        wasm = instance.exports;
        wasmModule = module;
        cachedBigInt64ArrayMemory0 = null;
        cachedDataViewMemory0 = null;
        cachedFloat64ArrayMemory0 = null;
        cachedUint32ArrayMemory0 = null;
        cachedUint8ArrayMemory0 = null;
        wasm.__wbindgen_start();
        return wasm;
    }

    async function __wbg_load(module, imports) {
        if (typeof Response === 'function' && module instanceof Response) {
            if (!module.ok) {
                throw new Error(`failed to fetch Wasm: ${module.status} ${module.statusText} fetching '${module.url}'`);
            }

            if (typeof WebAssembly.instantiateStreaming === 'function') {
                try {
                    return await WebAssembly.instantiateStreaming(module, imports);
                } catch (e) {
                    const validResponse = expectedResponseType(module.type);

                    if (validResponse && module.headers.get('Content-Type') !== 'application/wasm') {
                        console.warn("`WebAssembly.instantiateStreaming` failed because your server does not serve Wasm with `application/wasm` MIME type. Falling back to `WebAssembly.instantiate` which is slower. Original error:\n", e);

                    } else { throw e; }
                }
            }

            const bytes = await module.arrayBuffer();
            return await WebAssembly.instantiate(bytes, imports);
        } else {
            const instance = await WebAssembly.instantiate(module, imports);

            if (instance instanceof WebAssembly.Instance) {
                return { instance, module };
            } else {
                return instance;
            }
        }

        function expectedResponseType(type) {
            switch (type) {
                case 'basic': case 'cors': case 'default': return true;
            }
            return false;
        }
    }

    function initSync(module) {
        if (wasm !== undefined) return wasm;


        if (module !== undefined) {
            if (Object.getPrototypeOf(module) === Object.prototype) {
                ({module} = module)
            } else {
                console.warn('using deprecated parameters for `initSync()`; pass a single object instead')
            }
        }

        const imports = __wbg_get_imports();
        if (!(module instanceof WebAssembly.Module)) {
            module = new WebAssembly.Module(module);
        }
        const instance = new WebAssembly.Instance(module, imports);
        return __wbg_finalize_init(instance, module);
    }

    let __wbg_init_promise;
    async function __wbg_init(module_or_path) {
        if (wasm !== undefined) return wasm;
        if (__wbg_init_promise === undefined) {
            __wbg_init_promise = __wbg_init_once(module_or_path);
            __wbg_init_promise.catch(() => { __wbg_init_promise = undefined; });
        }
        return __wbg_init_promise;
    }

    async function __wbg_init_once(module_or_path) {

        if (module_or_path !== undefined) {
            if (Object.getPrototypeOf(module_or_path) === Object.prototype) {
                ({module_or_path} = module_or_path)
            } else {
                console.warn('using deprecated parameters for the initialization function; pass a single object instead')
            }
        }

        if (module_or_path === undefined && script_src !== undefined) {
            module_or_path = script_src.replace(/\.js$/, "_bg.wasm");
        }
        const imports = __wbg_get_imports();

        if (typeof module_or_path === 'string' || (typeof Request === 'function' && module_or_path instanceof Request) || (typeof URL === 'function' && module_or_path instanceof URL)) {
            module_or_path = fetch(module_or_path);
        }

        const { instance, module } = await __wbg_load(await module_or_path, imports);

        return __wbg_finalize_init(instance, module);
    }

    return Object.assign(__wbg_init, { initSync }, exports);
})({ __proto__: null });

/* RecoilSim's engine inside a web worker: the Rust engine (crates/, compiled to WebAssembly), on
   the site and in the local app alike. Every answer is the Rust engine's; its golden tests hold it
   to the old Python engine's answers (crates/golden/).
   Roles:  main  answers the page's requests       (request)
           job   runs one search / every-gun job   (runJob), reporting its status as it goes; it
                 can run job after job
           eval  scores setups for jobs            (port): one channel per job, kept between jobs
           kill  works out the Kill ranges page's tables of its data, gzipped, and is done
           diff  works out the changelog between two data sets (data.old, data.new), and is done
                 (these two: the local app, once per game update; the site has them ready-made) */
"use strict";
let cfg = null, rust = null;
const say = (m, t) => postMessage(m, t || []);
const getBytes = async (url, what) => {
  const r = await fetch(url);
  if (!r.ok) throw new Error(`couldn't load ${what} (${r.status})`);
  return new Uint8Array(await r.arrayBuffer());
};
const gunzip = async (u8) => new Uint8Array(await new Response(new Blob([u8]).stream().pipeThrough(new DecompressionStream("gzip"))).arrayBuffer());
const info = { ms: 0 };

const gzip = async (u8) => new Uint8Array(await new Response(new Blob([u8]).stream().pipeThrough(new CompressionStream("gzip"))).arrayBuffer());

/* false when the worker's done (kill, diff) */
async function boot(c) {
  cfg = c;
  const t0 = performance.now();
  say({ t: "boot", msg: c.role === "main" ? "Starting the simulator engine…" : "Starting the search engine…" });
  // the engine's code and the data download side by side
  // (on the site the engine's JavaScript side is part of this file: one download fewer)
  const code = (async () => { if (typeof wasm_bindgen === "undefined") importScripts(c.rust.js); await wasm_bindgen({ module_or_path: c.rust.wasm }); })();
  if (c.role === "diff") {
    const [a, b] = await Promise.all([getBytes(c.data.old, "the live game data"), getBytes(c.data.new, "the test place data")]);
    const [x, y] = await Promise.all([gunzip(a), gunzip(b), code]);
    say({ t: "diff", data: wasm_bindgen.changelog(x, y), ms: Math.round(performance.now() - t0) });
    return false;
  }
  const [gd, models] = await Promise.all([getBytes(c.data.game, "the gun data"), getBytes(c.data.models, "the gun models")]);
  const [g, m] = await Promise.all([gunzip(gd), gunzip(models), code]);
  if (c.role === "main") say({ t: "boot", msg: "Loading guns and attachments…" });
  rust = new wasm_bindgen.RustEngine(g, m);
  const r = crypto.getRandomValues(new Uint32Array(2));
  rust.stir(r[0], r[1]);
  rust.set_host(JSON.stringify(c.host || {}));
  info.ms = Math.round(performance.now() - t0);
  if (c.role === "kill") {
    const z = await gzip(new TextEncoder().encode(rust.kill_profiles(c.source)));
    say({ t: "kill", data: z.buffer, ms: Math.round(performance.now() - t0) }, [z.buffer]);
    return false;
  }
}

/* one setup scored here: what the search wants back */
const evalHere = (s) => { const data = rust.eval(s); return { code: rust.code, data, k: rust.take_k() }; };

/* ------------------------------------------------------------------ jobs */
let evals = [], waiting = [], seq = 0;
const pending = new Map();
function pump() {
  for (const w of evals) {
    if (w.load >= 2 || !waiting.length) continue;
    const t = waiting.shift();
    w.load++; pending.set(t.id, { w, res: t.res, rej: t.rej });
    w.port.postMessage({ t: "eval", id: t.id, data: t.data });
  }
}
function listen(ports) {
  for (const w of evals) w.port.close();  // the last job's helpers
  waiting = []; pending.clear();
  evals = ports.map((port) => {
    const w = { port, load: 0 };
    port.onmessage = (e) => {
      const p = pending.get(e.data.id);
      if (!p) return;
      pending.delete(e.data.id); w.load--;
      if (e.data.err) p.rej(new Error(e.data.err)); else p.res(e.data);
      pump();
    };
    return w;
  });
}

/* a search (SearchJob) or every-gun job (BatchJob): its setups scored on the helper workers, else
   here */
async function runJob(m) {
  const t0 = performance.now();
  const batch = m.kind === "batch";
  const job = batch ? new wasm_bindgen.BatchJob(rust, m.body) : new wasm_bindgen.SearchJob(rust, m.body);
  const parallel = !!(m.ports && m.ports.length);
  listen(parallel ? m.ports : []);
  const remote = (list) => Promise.all(list.map((s) => new Promise((res) => {
    const done = (r) => { job.item_done(); res(r); };
    waiting.push({ id: ++seq, data: s, res: done, rej: () => done(evalHere(s)) });  // a helper that couldn't: here
    pump();
  })));
  const local = async (list) => {
    await Promise.resolve();
    const out = [];
    let t = performance.now();
    for (const s of list) {
      out.push(evalHere(s));
      job.item_done();
      if (performance.now() - t > 100) { await new Promise((r) => setTimeout(r, 0)); t = performance.now(); }
    }
    return out;
  };
  const elapsed = () => Math.round((performance.now() - t0) / 100) / 10;
  // a search's status: SearchJob's plus id / done / result; an every-gun job's is complete (its table
  // included: the page asks for it as it fills)
  const status = (extra) => JSON.stringify(batch
    ? { id: m.id, ...JSON.parse(job.status(true)), elapsed: elapsed(), ...extra }
    : { id: m.id, done: false, error: null, result: null, ...JSON.parse(job.status()), elapsed: elapsed(), ...extra });
  say({ t: "jobmode", id: m.id, parallel, workers: evals.length });
  say({ t: "status", id: m.id, status: status() });
  const timer = setInterval(() => say({ t: "status", id: m.id, status: status() }), batch ? 400 : 200);
  try {
    const out = await job.run(parallel ? remote : local);
    clearInterval(timer);
    if (batch) say({ t: "status", id: m.id, status: JSON.stringify({ id: m.id, ...JSON.parse(out), elapsed: elapsed() }) });
    else say({ t: "status", id: m.id, status: status({ done: true, progress: 1, stage: "Done", result: JSON.parse(out) }) });
  } catch (err) {
    clearInterval(timer);
    say({ t: "status", id: m.id, status: status({ done: true, progress: 1, error: String((err && err.message) || err) }) });
  } finally {
    job.free();
    say({ t: "jobdone", id: m.id });
  }
}

/* ------------------------------------------------------------------ the page's requests */
function request(m) {
  const raw = m.raw ? new Uint8Array(m.raw) : new Uint8Array();
  const data = rust.request(m.method, m.path, JSON.stringify(m.q || {}), raw);
  return { code: rust.code, data: data.buffer, ctype: rust.ctype, extra: rust.extra };
}

/* an eval worker's end of a job's channel */
function serveEvals(port) {
  port.onmessage = (x) => {
    const d = x.data;
    let r;
    try { r = evalHere(d.data); } catch (err) { port.postMessage({ id: d.id, err: String((err && err.message) || err) }); return; }
    port.postMessage({ id: d.id, code: r.code, data: r.data, k: r.k }, r.k ? [r.k.buffer] : []);
  };
}

self.onmessage = async (e) => {
  const m = e.data;
  try {
    if (m.t === "boot") { if (await boot(m.cfg) !== false) say({ t: "ready", rust: { ok: true, ms: info.ms } }); }
    else if (m.t === "req") { const r = request(m); say({ t: "res", id: m.id, ...r }, [r.data]); }
    else if (m.t === "job") await runJob(m);
    else if (m.t === "port") serveEvals(m.port);
  } catch (err) {
    const msg = String((err && err.message) || err);
    if (m.t === "req") say({ t: "res", id: m.id, code: 500, data: new TextEncoder().encode(JSON.stringify({ error: msg.split("\n").filter(Boolean).pop() })).buffer, ctype: "application/json", extra: "{}" });
    else say({ t: "fail", what: m.t, id: m.id, error: msg });
  }
};
