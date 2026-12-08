//! Small C ABI. Requests run on workers; no JNI, TSF, HTTP server or Android API.
use crate::ai_assist::{self, runtime, AiAssistConfig};
use serde::Deserialize;
use serde_json::{json, Value};
use std::ffi::{c_char, c_void, CStr, CString};
use std::path::PathBuf;

pub type Complete = unsafe extern "C" fn(*mut c_void, bool, *const c_char, u64) -> *mut c_char;
pub type Release = unsafe extern "C" fn(*mut c_void, *mut c_char);

#[derive(Clone)]
struct Host {
    complete: Complete,
    release: Release,
    context: *mut c_void,
    revision: u64,
    read_learning: bool,
    benchmark_dictionary: Option<PathBuf>,
}
impl Host {
    fn keyboard_repair_request(
        &self,
        raw: &str,
        input: &str,
        context: &str,
        touch_hints: &str,
        input_mode: &str,
        timeout_ms: u64,
    ) -> Option<Option<Value>> {
        // Values must survive as bare JSON text for the C++ side: drop controls,
        // quotes and backslashes instead of escaping them.
        let clean = |text: &str| -> String {
            text.chars()
                .filter(|c| !c.is_control() && *c != '"' && *c != '\\')
                .collect()
        };
        let dictionary = self
            .benchmark_dictionary
            .clone()
            .or_else(runtime::reverse_dictionary_path)
            .map(|p| clean(&p.to_string_lossy()))
            .unwrap_or_default();
        let body = json!({
            "keyboard_repair": "1",
            "raw": clean(raw),
            "input": clean(input),
            "context": clean(context),
            "touch": clean(touch_hints),
            "mode": clean(input_mode),
            "dictionary": dictionary,
        });
        Some(
            runtime::CompletionBackend::complete(
                self,
                runtime::PREDICTION_SERVER_PORT,
                "",
                &body,
                timeout_ms,
            )
            .filter(|value| !value.is_null()),
        )
    }
}
impl runtime::CompletionBackend for Host {
    fn revision(&self) -> u64 {
        self.revision
    }
    fn read_learning(&self) -> bool {
        self.read_learning
    }
    fn cache_results(&self) -> bool {
        self.benchmark_dictionary.is_none()
    }
    // Repair runs in-process on the loaded model, so the native-worker gate is open.
    fn allow_native_worker(&self) -> bool {
        true
    }
    fn keyboard_repair(
        &self,
        raw: &str,
        input: &str,
        context: &str,
        timeout_ms: u64,
    ) -> Option<Option<Value>> {
        self.keyboard_repair_request(raw, input, context, "", "", timeout_ms)
    }
    fn keyboard_repair_with_hints(
        &self,
        raw: &str,
        input: &str,
        context: &str,
        touch_hints: &str,
        input_mode: &str,
        timeout_ms: u64,
    ) -> Option<Option<Value>> {
        self.keyboard_repair_request(raw, input, context, touch_hints, input_mode, timeout_ms)
    }
    fn complete(&self, port: u16, _path: &str, body: &Value, timeout_ms: u64) -> Option<Value> {
        let payload = CString::new(body.to_string()).ok()?;
        // The host returns real UTF-8 with an explicit release function.
        unsafe {
            let response = (self.complete)(
                self.context,
                port == runtime::PREDICTION_SERVER_PORT,
                payload.as_ptr(),
                timeout_ms,
            );
            if response.is_null() {
                return None;
            }
            let parsed = serde_json::from_slice(CStr::from_ptr(response).to_bytes()).ok();
            (self.release)(self.context, response);
            parsed
        }
    }
}

#[derive(Deserialize)]
struct Request {
    op: String,
    #[serde(default)]
    input: String,
    #[serde(default)]
    baseline: String,
    #[serde(default)]
    context: String,
    #[serde(default, rename = "baselineReading")]
    baseline_reading: String,
    #[serde(default)]
    raw: String,
    #[serde(default, rename = "touchHints")]
    touch_hints: String,
    #[serde(default, rename = "inputMode")]
    input_mode: String,
    #[serde(default, rename = "autoCorrectionStrength")]
    auto_correction_strength: String,
    #[serde(default, rename = "originReading")]
    origin_reading: String,
    #[serde(default, rename = "originRaw")]
    origin_raw: String,
    #[serde(default, rename = "originTouchHints")]
    origin_touch_hints: String,
    #[serde(default, rename = "appliedPrefix")]
    applied_prefix: String,
    #[serde(default = "default_true", rename = "englishFallbackEnabled")]
    english_fallback_enabled: bool,
}

fn default_true() -> bool {
    true
}

fn correction_suggestion_json(suggestion: &ai_assist::TypoSuggestion, automatic: bool) -> Value {
    json!({
        "text": suggestion.surface,
        "tokenReading": suggestion.token_reading,
        "tokenSurface": suggestion.token_surface,
        "autoApply": automatic,
        "relevance": if automatic { 100 } else if suggestion.learned { 70 } else { 30 }
    })
}

fn assist_config() -> AiAssistConfig {
    AiAssistConfig {
        enabled: true,
        // Android uses the same loaded model for correction and prediction.
        corrector_port: runtime::PREDICTION_SERVER_PORT,
        ..AiAssistConfig::default()
    }
}

fn dispatch_shared_benchmark_or_tuning(envelope: &Value) -> Option<Result<Value, String>> {
    let op = envelope["op"].as_str()?;
    let run = || -> Result<Value, String> {
        if op == "benchmarkQuickWorkload" {
            let total_cases = envelope["totalCases"]
                .as_u64()
                .ok_or("missing totalCases")? as usize;
            let (warmup, measured) = ai_assist::benchmark::quick_workload_indices(total_cases)?;
            return Ok(json!({
                "warmupIndices": warmup,
                "measuredIndices": measured,
                "passes": ai_assist::benchmark::QUICK_MEASUREMENT_PASSES,
            }));
        }
        if op == "benchmarkSelectMedianPasses" {
            let passes: Vec<Vec<Value>> =
                serde_json::from_value(envelope["passes"].clone()).map_err(|e| e.to_string())?;
            let rows = ai_assist::benchmark::select_median_passes(&passes)?;
            return Ok(json!({ "rows": rows }));
        }
        if op == "benchmarkSummarize" {
            let kind = envelope["kind"].as_str().ok_or("missing kind")?;
            let rows: Vec<Value> =
                serde_json::from_value(envelope["rows"].clone()).map_err(|e| e.to_string())?;
            let items: Option<Vec<Value>> = envelope
                .get("items")
                .filter(|v| !v.is_null())
                .cloned()
                .map(serde_json::from_value)
                .transpose()
                .map_err(|e| e.to_string())?;
            let wall_ms = envelope["wallMs"].as_f64().unwrap_or(0.0);
            return Ok(ai_assist::benchmark::summarize_results(
                kind,
                &rows,
                items.as_deref(),
                wall_ms,
            ));
        }
        if op == "cpuTuningParseTopology" {
            let freqs: Vec<Option<u32>> = serde_json::from_value(
                envelope
                    .get("perCoreMaxFreqKHz")
                    .cloned()
                    .unwrap_or_else(|| json!([])),
            )
            .map_err(|e| e.to_string())?;
            let caps: Vec<Option<u32>> = serde_json::from_value(
                envelope
                    .get("perCoreCapacity")
                    .cloned()
                    .unwrap_or_else(|| json!([])),
            )
            .map_err(|e| e.to_string())?;
            let available = envelope["availableProcessors"].as_u64().unwrap_or(1) as usize;
            let topo = crate::cpu_tuning::parse_sysfs_topology(&freqs, &caps, available);
            let sig = topo.signature();
            let mut out = serde_json::to_value(&topo).map_err(|e| e.to_string())?;
            out["signature"] = json!(sig);
            out["schemaVersion"] = json!(crate::cpu_tuning::CURRENT_TUNING_VERSION);
            return Ok(out);
        }
        if op == "cpuTuningCandidateConfigs" {
            let topo: crate::cpu_tuning::CpuTopology =
                serde_json::from_value(envelope["topology"].clone()).map_err(|e| e.to_string())?;
            let model_bytes = envelope["modelSizeBytes"].as_u64().unwrap_or(0);
            let configs = crate::cpu_tuning::candidate_configs(&topo, model_bytes);
            return Ok(json!({ "configs": configs }));
        }
        if op == "cpuTuningSelectBest" {
            let measurements: Vec<crate::cpu_tuning::RuntimeTuningMeasurement> =
                serde_json::from_value(envelope["measurements"].clone())
                    .map_err(|e| e.to_string())?;
            let winner = crate::cpu_tuning::select_best(&measurements);
            return Ok(json!({ "winner": winner }));
        }
        if op == "cpuTuningParallelPairs" {
            let topo: crate::cpu_tuning::CpuTopology =
                serde_json::from_value(envelope["topology"].clone()).map_err(|e| e.to_string())?;
            let best_decode = envelope["bestConversionDecode"].as_u64().unwrap_or(2) as u32;
            let best_batch = envelope["bestConversionBatch"].as_u64().map(|v| v as u32);
            let dmf = envelope["directModelFirst"].as_bool().unwrap_or(true);
            let pairs =
                crate::cpu_tuning::parallel_candidate_pairs(&topo, best_decode, best_batch, dmf);
            return Ok(json!({ "pairs": pairs }));
        }
        if op == "cpuTuningSelectBestParallel" {
            let measurements: Vec<crate::cpu_tuning::ParallelTuningMeasurement> =
                serde_json::from_value(envelope["measurements"].clone())
                    .map_err(|e| e.to_string())?;
            let winner = crate::cpu_tuning::select_best_parallel(&measurements);
            return Ok(json!({ "winner": winner }));
        }
        if op == "cpuTuningDeriveTypoThreads" {
            let topo: crate::cpu_tuning::CpuTopology =
                serde_json::from_value(envelope["topology"].clone()).map_err(|e| e.to_string())?;
            let conv_decode = envelope["conversionDecodeThreads"].as_u64().unwrap_or(2) as u32;
            let conv_batch = envelope["conversionBatchThreads"]
                .as_u64()
                .map(|v| v as u32);
            let (typo_decode, typo_batch) =
                crate::cpu_tuning::derive_typo_threads(&topo, conv_decode, conv_batch);
            return Ok(json!({
                "typoDecodeThreads": typo_decode,
                "typoBatchThreads": typo_batch,
            }));
        }
        if op == "cpuTuningDefaultFallback" {
            let topo: crate::cpu_tuning::CpuTopology =
                serde_json::from_value(envelope["topology"].clone()).map_err(|e| e.to_string())?;
            let model_bytes = envelope["modelSizeBytes"].as_u64().unwrap_or(0);
            let fallback = crate::cpu_tuning::default_fallback(&topo, model_bytes);
            return Ok(json!({
                "decodeThreads": fallback.decode_threads,
                "batchThreads": fallback.batch_threads,
                "typoDecodeThreads": fallback.typo_decode_threads,
                "typoBatchThreads": fallback.typo_batch_threads,
                "directModelFirst": fallback.direct_model_first,
                "schemaVersion": fallback.tuning_version,
            }));
        }
        unreachable!()
    };
    if matches!(
        op,
        "benchmarkQuickWorkload"
            | "benchmarkSelectMedianPasses"
            | "benchmarkSummarize"
            | "cpuTuningParseTopology"
            | "cpuTuningCandidateConfigs"
            | "cpuTuningSelectBest"
            | "cpuTuningParallelPairs"
            | "cpuTuningSelectBestParallel"
            | "cpuTuningDeriveTypoThreads"
            | "cpuTuningDefaultFallback"
    ) {
        Some(run())
    } else {
        None
    }
}

pub fn dispatch(value: &str) -> Result<Value, String> {
    let envelope: Value = serde_json::from_str(value).map_err(|e| e.to_string())?;
    if envelope["op"] == "configurePaths" {
        let settings = envelope["settings"]
            .as_str()
            .ok_or("missing settings path")?;
        let reverse = envelope["reverse"]
            .as_str()
            .ok_or("missing reverse dictionary path")?;
        let _ = runtime::configure_paths(runtime::Paths {
            settings: settings.into(),
            reverse_dictionary: reverse.into(),
        });
        ai_assist::learning::load_learning_store();
        ai_assist::english_learning::load_english_learning_store();
        return Ok(Value::Null);
    }
    if envelope["op"] == "setVocabulary" {
        let entries = envelope["entries"].as_array().ok_or("missing vocabulary")?;
        if entries.len() > crate::conversion_policy::MAX_USER_DICTIONARY_ENTRIES {
            return Err("too many vocabulary entries".into());
        }
        ai_assist::set_user_dictionary_vocabulary(
            entries
                .iter()
                .filter_map(|entry| Some((entry["reading"].as_str()?, entry["word"].as_str()?))),
        );
        return Ok(Value::Null);
    }
    if envelope["op"] == "inputPolicy" {
        use crate::conversion_policy as policy;
        return Ok(json!({
            "version": policy::INPUT_POLICY_VERSION,
            "immediateCommit": policy::IMMEDIATE_COMMIT_CHARS,
            "punctuation": policy::PUNCTUATION_FOR_READING
                .iter()
                .map(|(from, to)| json!({"from": from.to_string(), "to": to.to_string()}))
                .collect::<Vec<_>>(),
            "symbolFullwidth": policy::CHARACTER_WIDTH_SYMBOL_DEFAULTS
                .iter()
                .map(|(symbol, fullwidth)| json!({"symbol": symbol, "fullwidth": fullwidth}))
                .collect::<Vec<_>>(),
        }));
    }
    if envelope["op"] == "autoCommit" {
        use crate::conversion_policy as policy;
        use std::collections::VecDeque;
        let raw = envelope["raw"].as_str().ok_or("missing raw input")?;
        let reading = envelope["input"].as_str().ok_or("missing reading")?;
        let entries = envelope["history"]
            .as_array()
            .ok_or("missing inference history")?;
        if entries.len() > 128 || raw.chars().count() > 4096 {
            return Err("history exceeds limits".into());
        }
        let mut snapshots = Vec::new();
        let mut history = VecDeque::new();
        for entry in entries {
            let surface = entry["surface"].as_str().ok_or("missing surface")?;
            policy::push_live_conversion_history(&mut history, surface);
            snapshots.push(policy::LiveConversionPrefixSnapshot {
                raw_input_len: entry["rawCount"].as_u64().ok_or("missing input count")? as usize,
                hiragana_len: entry["readingCount"]
                    .as_u64()
                    .ok_or("missing reading count")? as usize,
                preview: surface.into(),
            });
        }
        let preview = envelope["baseline"].as_str().unwrap_or_default();
        let mode = envelope["mode"]
            .as_str()
            .map(policy::AutoCommitLiveConversionMode::from_str_lossy)
            .unwrap_or_default();
        let top_token_margins = envelope["topTokenMargins"]
            .as_str()
            .map(parse_token_logit_margins)
            .unwrap_or_default();
        return Ok(
            policy::find_auto_commit_live_conversion_snapshot_with_policy(
                raw,
                reading,
                preview,
                "",
                &snapshots,
                &history,
                mode,
                &top_token_margins,
            )
            .map(|s| json!({"readingLength":s.hiragana_len,"surface":s.preview}))
            .unwrap_or(Value::Null),
        );
    }
    if envelope["op"] == "englishSuggest" {
        let prefix = envelope["input"].as_str().unwrap_or_default();
        if prefix.chars().count() > 64 {
            return Err("english prefix exceeds limits".into());
        }
        let limit = envelope["limit"].as_u64().unwrap_or(8).clamp(1, 32) as usize;
        let read_learning = envelope["readLearning"].as_bool().unwrap_or(false);
        let suggestions =
            ai_assist::english_learning::suggest_english(prefix, limit, read_learning);
        let promoted_prefix =
            read_learning && ai_assist::english_learning::is_promoted_english_word(prefix);
        return Ok(json!({
            "suggestions": suggestions,
            "promotedPrefix": promoted_prefix,
        }));
    }
    if envelope["op"] == "englishRecord" {
        let prefix = envelope["prefix"].as_str().unwrap_or_default();
        let word = envelope["word"].as_str().unwrap_or_default();
        if prefix.chars().count() > 64 || word.chars().count() > 64 {
            return Err("english learning record exceeds limits".into());
        }
        let explicit_selection = envelope["explicitSelection"].as_bool().unwrap_or(false);
        let in_dictionary = envelope["inDictionary"].as_bool().unwrap_or(false);
        let (_, saved) = ai_assist::english_learning::record_english_word(
            prefix,
            word,
            explicit_selection,
            in_dictionary,
        );
        return Ok(json!({ "saved": saved }));
    }
    if envelope["op"] == "englishForget" {
        let word = envelope["word"].as_str().unwrap_or_default();
        let prefix = envelope["prefix"].as_str().filter(|s| !s.is_empty());
        if word.chars().count() > 64 || prefix.is_some_and(|p| p.chars().count() > 64) {
            return Err("english forget request exceeds limits".into());
        }
        return Ok(json!({
            "forgot": ai_assist::english_learning::forget_english_word(word, prefix),
        }));
    }
    if envelope["op"] == "englishForgetAll" {
        return Ok(json!({
            "forgot": ai_assist::english_learning::clear_english_learning(),
        }));
    }
    if envelope["op"] == "englishDictionaryImport" {
        let source = envelope["source"]
            .as_str()
            .ok_or("missing decompressed dictionary path")?;
        let destination = envelope["destination"]
            .as_str()
            .ok_or("missing cache path")?;
        let limit = envelope["limit"]
            .as_u64()
            .unwrap_or(crate::english_dictionary::DEFAULT_WORD_LIMIT as u64)
            .clamp(1_000, 200_000) as usize;
        let bytes = std::fs::read(source).map_err(|error| error.to_string())?;
        if bytes.len() > 32 * 1024 * 1024 {
            return Err("english dictionary payload exceeds limits".into());
        }
        let words =
            crate::english_dictionary::import(&bytes, std::path::Path::new(destination), limit)?;
        return Ok(json!({ "words": words }));
    }
    if envelope["op"] == "englishPromotedWords" {
        let read_learning = envelope["readLearning"].as_bool().unwrap_or(false);
        let words = if read_learning {
            ai_assist::english_learning::promoted_english_words()
        } else {
            Vec::new()
        };
        return Ok(json!({ "words": words }));
    }
    // 共通ベンチマーク採点（純関数、推論なし）。Windows/Android が同一結果にする。
    if envelope["op"] == "benchmarkScoreConversion" {
        let output = envelope["output"].as_str().ok_or("missing output")?;
        let expected = envelope["expected"].as_str().ok_or("missing expected")?;
        let acceptable: Vec<String> = envelope["acceptable"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default();
        let forbidden: Vec<String> = envelope["forbidden"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default();
        let score =
            ai_assist::benchmark::score_conversion(output, expected, &acceptable, &forbidden);
        return Ok(json!({ "isCorrect": score.is_correct, "reason": score.reason }));
    }
    if envelope["op"] == "benchmarkScoreTypo" {
        let is_clean = envelope["isClean"].as_bool().ok_or("missing isClean")?;
        let expected = envelope["expected"].as_str().ok_or("missing expected")?;
        let acceptable: Vec<String> = envelope["acceptable"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default();
        let input_reading = envelope["inputReading"].as_str().unwrap_or("");
        let main_output = envelope["mainOutput"].as_str().unwrap_or("");
        let suggestion = envelope["suggestion"].as_str();
        let score = ai_assist::benchmark::score_typo(
            is_clean,
            expected,
            &acceptable,
            input_reading,
            main_output,
            suggestion,
        );
        return Ok(
            json!({ "status": score.status.as_str(), "suggestionExact": score.suggestion_exact }),
        );
    }
    if envelope["op"] == "benchmarkScorePredictive" {
        let prediction = envelope["prediction"].as_str();
        let full_sentence = envelope["fullSentence"]
            .as_str()
            .ok_or("missing fullSentence")?;
        let expected_continuation = envelope["expectedContinuation"]
            .as_str()
            .ok_or("missing expectedContinuation")?;
        let acceptable: Vec<String> = envelope["acceptableContinuations"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default();
        let ok = ai_assist::benchmark::score_predictive(
            prediction,
            full_sentence,
            expected_continuation,
            &acceptable,
        );
        return Ok(json!({ "isMatch": ok }));
    }
    if envelope["op"] == "benchmarkLatencyPercentiles" {
        let latencies: Vec<f64> = envelope["latencies"]
            .as_array()
            .map(|a| a.iter().filter_map(|v| v.as_f64()).collect())
            .unwrap_or_default();
        let (p50, p95, p99) = ai_assist::benchmark::latency_percentiles(&latencies);
        return Ok(json!({ "p50": p50, "p95": p95, "p99": p99 }));
    }
    if let Some(reply) = dispatch_shared_benchmark_or_tuning(&envelope) {
        return reply;
    }
    let request: Request = serde_json::from_str(value).map_err(|e| e.to_string())?;
    if request.input.chars().count() > 512
        || request.baseline.chars().count() > 2048
        || request.context.chars().count() > 4096
        || request.baseline_reading.chars().count() > 512
        || request.raw.chars().count() > 256
        || request.touch_hints.chars().count() > 4096
        || request.origin_reading.chars().count() > 512
        || request.origin_raw.chars().count() > 256
        || request.origin_touch_hints.chars().count() > 4096
        || request.applied_prefix.chars().count() > 512
    {
        return Err("request exceeds engine limits".into());
    }
    if !matches!(
        request.input_mode.as_str(),
        "" | "qwerty" | "qwerty_swipe_sym" | "flick" | "flick_toggle"
    ) {
        return Err("invalid inputMode".into());
    }
    let mut config = assist_config();
    config.english_fallback_enabled = request.english_fallback_enabled;
    let Some(assist_reading) = crate::assist_policy::assist_reading(
        &request.input,
        &request.baseline_reading,
        request.op == "correction",
    ) else {
        return Ok(Value::Null);
    };
    let strength = if request.auto_correction_strength.trim().is_empty() {
        crate::assist_policy::AutoTypoCorrectionStrength::Standard
    } else {
        crate::assist_policy::AutoTypoCorrectionStrength::from_str_lossy(
            &request.auto_correction_strength,
        )
    };
    match request.op.as_str() {
        "correction" => {
            let refinement = (!request.origin_reading.is_empty()
                && !request.applied_prefix.is_empty())
            .then(|| ai_assist::corrector::AutoRefinementContext {
                origin_reading: &request.origin_reading,
                origin_raw: &request.origin_raw,
                origin_touch_hints: &request.origin_touch_hints,
                applied_prefix: &request.applied_prefix,
            });
            Ok(
                match ai_assist::corrector::suggest_composition_outcome(
                    &request.context,
                    assist_reading,
                    &request.baseline,
                    &request.raw,
                    &request.touch_hints,
                    &request.input_mode,
                    refinement,
                    strength,
                    &config,
                ) {
                    ai_assist::corrector::CorrectionOutcome::RevertToOrigin => {
                        json!({"revertToOrigin": true, "autoApply": true, "relevance": 100})
                    }
                    ai_assist::corrector::CorrectionOutcome::EnglishCandidate {
                        primary,
                        secondary,
                    } => {
                        let filtered_secondary: Vec<String> = secondary
                            .into_iter()
                            .filter(|s| !s.is_empty() && s != &request.baseline)
                            .collect();
                        if let Some(text) =
                            primary.filter(|t| !t.is_empty() && t != &request.baseline)
                        {
                            json!({
                                "text": text,
                                "promoteToTopCandidate": true,
                                "isEnglishFallback": true,
                                "secondaryCandidates": filtered_secondary,
                                "autoApply": false,
                                "relevance": 0
                            })
                        } else if let Some(first_sec) = filtered_secondary.first().cloned() {
                            json!({
                                "text": first_sec,
                                "promoteToTopCandidate": false,
                                "isEnglishFallback": true,
                                "secondaryCandidates": filtered_secondary,
                                "autoApply": false,
                                "relevance": 0
                            })
                        } else {
                            Value::Null
                        }
                    }
                    ai_assist::corrector::CorrectionOutcome::Suggestion {
                        suggestion,
                        auto_apply,
                        ..
                    } if suggestion.surface != request.baseline
                        && suggestion.surface != request.input =>
                    {
                        correction_suggestion_json(&suggestion, auto_apply)
                    }
                    _ => Value::Null,
                },
            )
        }
        "prediction" => Ok(ai_assist::prediction::suggest(
            &request.context,
            assist_reading,
            &request.baseline,
            &config,
        )
        .map(|s| {
            json!({"text": format!("{}{}", request.baseline, s.continuation),
                "continuation": s.continuation, "relevance": s.relevance})
        })
        .unwrap_or(Value::Null)),
        "macros" => Ok(json!(ai_assist::current_expansions(&request.input)
            .iter()
            .map(|m| &m.text)
            .collect::<Vec<_>>())),
        "clear" => {
            ai_assist::corrector::clear_cache();
            ai_assist::prediction::clear_cache();
            Ok(Value::Null)
        }
        "learn" => {
            Ok(json!({"saved": ai_assist::record_learned_typo(&request.input, &request.baseline)}))
        }
        "recordTypoUndo" => {
            let count = ai_assist::record_typo_undo(&request.input, &request.baseline);
            Ok(json!({"saved": count > 0, "undoCount": count}))
        }
        "forget" => Ok(
            json!({"forgot": ai_assist::learning::forget_learned_typo(&request.input, &request.baseline)}),
        ),
        "forgetAll" => Ok(json!({"forgot": ai_assist::learning::clear_learned_typos()})),
        "learningStats" => Ok(json!({
            "typoCount": ai_assist::learning::learned_typo_count(),
            "englishCount": ai_assist::english_learning::learned_english_count(),
        })),
        _ => Err("unknown engine operation".into()),
    }
}

/// # Safety
/// `request` is NUL-terminated UTF-8. Callbacks and context remain valid until return.
#[no_mangle]
pub unsafe extern "C" fn zerocon_assist_request(
    request: *const c_char,
    complete: Complete,
    release: Release,
    context: *mut c_void,
) -> *mut c_char {
    let result = std::panic::catch_unwind(|| {
        let request = if request.is_null() {
            return Err("null request".into());
        } else {
            CStr::from_ptr(request)
                .to_str()
                .map_err(|e| e.to_string())?
        };
        let envelope = serde_json::from_str::<Value>(request).map_err(|e| e.to_string())?;
        if envelope["op"] == "benchmark_info" {
            ai_assist::benchmark::reset_session();
            return Ok(json!({"batch_size": ai_assist::benchmark::BATCH_SIZE}));
        }
        if envelope["op"] == "benchmark" {
            let cases = serde_json::from_value::<Vec<ai_assist::benchmark::Case>>(
                envelope["cases"].clone(),
            )
            .map_err(|e| e.to_string())?;
            use ai_assist::benchmark::{self, ConversionScope};
            use runtime::CompletionBackend;
            let scope: ai_assist::benchmark::ConversionScope = envelope
                .get("scope")
                .cloned()
                .map(serde_json::from_value)
                .transpose()
                .map_err(|e| e.to_string())?
                .unwrap_or_default();
            let dictionary = std::path::Path::new(envelope["dictionary"].as_str().unwrap_or(""));
            let host = Host {
                complete,
                release,
                context,
                revision: 0,
                read_learning: false,
                benchmark_dictionary: (scope == ConversionScope::Typo)
                    .then(|| dictionary.to_owned()),
            };
            let convert = |reading: &str, context: &str| {
                let reply =
                    host.complete(0, "", &json!({"reading": reading, "context": context}), 0)?;
                serde_json::from_value(reply).ok()
            };
            if scope == ConversionScope::Candidates {
                return benchmark::run_candidate_batch(&cases, convert)
                    .map(|rows| json!({"rows": rows}));
            }
            if scope == ConversionScope::Typo {
                if cases.is_empty() || cases.len() > benchmark::BATCH_SIZE {
                    return Err("invalid benchmark batch size".into());
                }
                let enabled = envelope["typo_enabled"]
                    .as_bool()
                    .ok_or("missing typo_enabled")?;
                let config = assist_config();
                return runtime::with_backend(Box::new(host.clone()), || {
                    let rows = cases
                        .iter()
                        .map(|case| {
                            if enabled {
                                benchmark::run_typo_case_repair_first(
                                    case,
                                    dictionary,
                                    convert,
                                    |context, reading, raw| {
                                        ai_assist::corrector::suggest_composition_with_input_hints(
                                            context, reading, reading, raw, "", "", &config,
                                        )
                                    },
                                    |context, reading, baseline| {
                                        ai_assist::corrector::suggest_composition_heuristic(
                                            context, reading, baseline, &config,
                                        )
                                    },
                                )
                            } else {
                                benchmark::run_typo_case(case, dictionary, convert, |_, _, _, _| {
                                    None
                                })
                            }
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                    Ok(json!({"rows": rows}))
                });
            }
            return benchmark::run_batch(&cases, dictionary, move |prompt, tokens, timeout| {
                let request = json!({"prompt": prompt, "n_predict": tokens});
                let reply = host.complete(0, "", &request, timeout)?;
                serde_json::from_value(reply).ok()
            })
            .map(|rows| json!({"rows": rows}));
        }
        let revision = envelope["revision"].as_u64().unwrap_or(0);
        let read_learning = envelope["readLearning"].as_bool().unwrap_or(false);
        runtime::with_backend(
            Box::new(Host {
                complete,
                release,
                context,
                revision,
                read_learning,
                benchmark_dictionary: None,
            }),
            || dispatch(request),
        )
    });
    let value = match result {
        Ok(Ok(value)) => value,
        Ok(Err(error)) => json!({"error": error}),
        Err(_) => json!({"error": "engine panic"}),
    };
    CString::new(value.to_string()).unwrap().into_raw()
}

/// # Safety
/// Only free pointers returned by `zerocon_assist_request`, once.
#[no_mangle]
pub unsafe extern "C" fn zerocon_engine_free(value: *mut c_char) {
    if !value.is_null() {
        drop(CString::from_raw(value));
    }
}

/// # Safety
/// `request` is a NUL-terminated UTF-8 string, valid until this call returns.
/// Free the returned string once with `zerocon_engine_free`.
#[no_mangle]
pub unsafe extern "C" fn zerocon_assist_policy(request: *const c_char) -> *mut c_char {
    let result = std::panic::catch_unwind(|| {
        if request.is_null() {
            return Err("null policy request".into());
        }
        let request = CStr::from_ptr(request)
            .to_str()
            .map_err(|error| error.to_string())?;
        if let Ok(envelope) = serde_json::from_str::<Value>(request) {
            if let Some(reply) = dispatch_shared_benchmark_or_tuning(&envelope) {
                return reply;
            }
        }
        crate::assist_policy::dispatch(request)
    });
    let value = match result {
        Ok(Ok(value)) => value,
        Ok(Err(error)) => json!({"error": error}),
        Err(_) => json!({"error": "assist policy panic"}),
    };
    CString::new(value.to_string()).unwrap().into_raw()
}

// =============================================================================
// Primitive Handle C ABI for Unified ComposingBuffer (Zero-JSON UI-Thread Path)
// =============================================================================

fn composing_c_string(text: &str) -> *mut c_char {
    CString::new(text)
        .unwrap_or_else(|_| CString::new("").unwrap())
        .into_raw()
}

fn export_swift_elements_json(buffer: &crate::composing_buffer::ComposingBuffer) -> String {
    let mut elements: Vec<Value> = Vec::new();
    let mut pending_text = String::new();
    let mut pending_style: Option<crate::composing_buffer::InputStyle> = None;

    let style_name = |style: crate::composing_buffer::InputStyle| -> &'static str {
        match style {
            crate::composing_buffer::InputStyle::Roman2Kana => "ROMAN2KANA",
            crate::composing_buffer::InputStyle::Direct => "DIRECT",
            crate::composing_buffer::InputStyle::Frozen => "FROZEN",
        }
    };

    let flush = |elements: &mut Vec<Value>,
                 pending_text: &mut String,
                 pending_style: &mut Option<crate::composing_buffer::InputStyle>| {
        if let Some(style) = pending_style.take() {
            if !pending_text.is_empty() {
                elements.push(json!({
                    "text": std::mem::take(pending_text),
                    "style": style_name(style),
                }));
            }
        }
    };

    for elem in buffer.elements() {
        match elem.piece {
            crate::composing_buffer::InputPiece::Char(ch) => {
                if pending_style != Some(elem.style) {
                    flush(&mut elements, &mut pending_text, &mut pending_style);
                    pending_style = Some(elem.style);
                }
                pending_text.push(ch);
            }
            crate::composing_buffer::InputPiece::Separator => {
                flush(&mut elements, &mut pending_text, &mut pending_style);
                elements.push(json!({
                    "separator": true,
                    "style": style_name(elem.style),
                }));
            }
        }
    }
    flush(&mut elements, &mut pending_text, &mut pending_style);
    Value::Array(elements).to_string()
}

#[no_mangle]
pub extern "C" fn zerocon_composing_new() -> u64 {
    Box::into_raw(Box::new(crate::composing_buffer::ComposingBuffer::new())) as usize as u64
}

/// # Safety
/// `handle` must be 0 or a valid pointer returned by `zerocon_composing_new` / `zerocon_composing_clone`.
#[no_mangle]
pub unsafe extern "C" fn zerocon_composing_clone(handle: u64) -> u64 {
    if handle == 0 {
        return zerocon_composing_new();
    }
    let buffer = &*(handle as usize as *const crate::composing_buffer::ComposingBuffer);
    Box::into_raw(Box::new(buffer.clone())) as usize as u64
}

/// # Safety
/// `handle` must be 0 or a valid pointer returned by `zerocon_composing_new` / `zerocon_composing_clone`, freed once.
#[no_mangle]
pub unsafe extern "C" fn zerocon_composing_free(handle: u64) {
    if handle != 0 {
        drop(Box::from_raw(
            handle as usize as *mut crate::composing_buffer::ComposingBuffer,
        ));
    }
}

/// # Safety
/// `handle` must be a valid `ComposingBuffer` handle.
#[no_mangle]
pub unsafe extern "C" fn zerocon_composing_clear(handle: u64) {
    if handle != 0 {
        let buffer = &mut *(handle as usize as *mut crate::composing_buffer::ComposingBuffer);
        buffer.clear();
    }
}

/// # Safety
/// `dst` and `src` must be valid `ComposingBuffer` handles.
#[no_mangle]
pub unsafe extern "C" fn zerocon_composing_restore_from(dst: u64, src: u64) {
    if dst != 0 && src != 0 && dst != src {
        let dst_buf = &mut *(dst as usize as *mut crate::composing_buffer::ComposingBuffer);
        let src_buf = &*(src as usize as *const crate::composing_buffer::ComposingBuffer);
        dst_buf.restore_from(src_buf);
    }
}

/// # Safety
/// `handle` must be valid. Free returned string with `zerocon_engine_free`.
#[no_mangle]
pub unsafe extern "C" fn zerocon_composing_insert_char(
    handle: u64,
    codepoint: u32,
    style: i32,
) -> *mut c_char {
    if handle == 0 {
        return composing_c_string("");
    }
    let buffer = &mut *(handle as usize as *mut crate::composing_buffer::ComposingBuffer);
    let style = crate::composing_buffer::InputStyle::from_i32(style)
        .unwrap_or(crate::composing_buffer::InputStyle::Direct);
    if let Some(ch) = char::from_u32(codepoint) {
        let mut utf8 = [0u8; 4];
        buffer.insert_at_cursor(ch.encode_utf8(&mut utf8), style);
    }
    composing_c_string(buffer.convert_target())
}

/// # Safety
/// `handle` and `text` must be valid. Free returned string with `zerocon_engine_free`.
#[no_mangle]
pub unsafe extern "C" fn zerocon_composing_insert_str(
    handle: u64,
    text: *const c_char,
    style: i32,
) -> *mut c_char {
    if handle == 0 {
        return composing_c_string("");
    }
    let buffer = &mut *(handle as usize as *mut crate::composing_buffer::ComposingBuffer);
    let style = crate::composing_buffer::InputStyle::from_i32(style)
        .unwrap_or(crate::composing_buffer::InputStyle::Direct);
    if !text.is_null() {
        if let Ok(s) = CStr::from_ptr(text).to_str() {
            buffer.insert_at_cursor(s, style);
        }
    }
    composing_c_string(buffer.convert_target())
}

/// # Safety
/// `handle` must be valid. Free returned string with `zerocon_engine_free`.
#[no_mangle]
pub unsafe extern "C" fn zerocon_composing_delete_backward(handle: u64, count: i32) -> *mut c_char {
    if handle == 0 {
        return composing_c_string("");
    }
    let buffer = &mut *(handle as usize as *mut crate::composing_buffer::ComposingBuffer);
    if count > 0 {
        buffer.delete_backward(count as usize);
    }
    composing_c_string(buffer.convert_target())
}

/// # Safety
/// `handle` must be valid. Free returned string with `zerocon_engine_free`.
#[no_mangle]
pub unsafe extern "C" fn zerocon_composing_delete_forward(handle: u64, count: i32) -> *mut c_char {
    if handle == 0 {
        return composing_c_string("");
    }
    let buffer = &mut *(handle as usize as *mut crate::composing_buffer::ComposingBuffer);
    if count > 0 {
        buffer.delete_forward(count as usize);
    }
    composing_c_string(buffer.convert_target())
}

/// # Safety
/// `handle` must be valid.
#[no_mangle]
pub unsafe extern "C" fn zerocon_composing_move_cursor(handle: u64, delta: i32) -> i32 {
    if handle == 0 {
        return 0;
    }
    let buffer = &mut *(handle as usize as *mut crate::composing_buffer::ComposingBuffer);
    buffer.move_cursor(delta as isize) as i32
}

/// # Safety
/// `handle` must be valid.
#[no_mangle]
pub unsafe extern "C" fn zerocon_composing_set_cursor_utf16(handle: u64, utf16_offset: i32) -> i32 {
    if handle == 0 {
        return 0;
    }
    let buffer = &mut *(handle as usize as *mut crate::composing_buffer::ComposingBuffer);
    buffer.set_cursor_utf16(utf16_offset.max(0) as usize) as i32
}

/// # Safety
/// `handle` must be valid. Free returned string with `zerocon_engine_free`.
#[no_mangle]
pub unsafe extern "C" fn zerocon_composing_prefix_complete_utf16(
    handle: u64,
    utf16_count: i32,
) -> *mut c_char {
    if handle == 0 {
        return composing_c_string("");
    }
    let buffer = &mut *(handle as usize as *mut crate::composing_buffer::ComposingBuffer);
    if utf16_count > 0 {
        buffer.prefix_complete_utf16(utf16_count as usize);
    }
    composing_c_string(buffer.convert_target())
}

/// # Safety
/// `handle` must be valid. Free returned string with `zerocon_engine_free`.
#[no_mangle]
pub unsafe extern "C" fn zerocon_composing_convert_target(handle: u64) -> *mut c_char {
    if handle == 0 {
        return composing_c_string("");
    }
    let buffer = &*(handle as usize as *const crate::composing_buffer::ComposingBuffer);
    composing_c_string(buffer.convert_target())
}

/// # Safety
/// `handle` must be valid.
#[no_mangle]
pub unsafe extern "C" fn zerocon_composing_cursor_utf16(handle: u64) -> i32 {
    if handle == 0 {
        return 0;
    }
    let buffer = &*(handle as usize as *const crate::composing_buffer::ComposingBuffer);
    buffer.cursor_utf16() as i32
}

/// # Safety
/// `handle` must be valid.
#[no_mangle]
pub unsafe extern "C" fn zerocon_composing_char_piece_count(handle: u64) -> i32 {
    if handle == 0 {
        return 0;
    }
    let buffer = &*(handle as usize as *const crate::composing_buffer::ComposingBuffer);
    buffer.char_piece_count() as i32
}

/// # Safety
/// `handle` must be valid.
#[no_mangle]
pub unsafe extern "C" fn zerocon_composing_is_all_direct(handle: u64) -> bool {
    if handle == 0 {
        return false;
    }
    let buffer = &*(handle as usize as *const crate::composing_buffer::ComposingBuffer);
    buffer.is_all_direct()
}

/// # Safety
/// `handle` must be valid.
#[no_mangle]
pub unsafe extern "C" fn zerocon_composing_is_independent_boundary_utf16(
    handle: u64,
    utf16_offset: i32,
) -> bool {
    if handle == 0 || utf16_offset < 0 {
        return false;
    }
    let buffer = &*(handle as usize as *const crate::composing_buffer::ComposingBuffer);
    buffer.is_independent_input_boundary_utf16(utf16_offset as usize)
}

/// # Safety
/// `handle` must be valid. Returns null if not pure romaji at end; otherwise free with `zerocon_engine_free`.
#[no_mangle]
pub unsafe extern "C" fn zerocon_composing_raw_romaji(handle: u64) -> *mut c_char {
    if handle == 0 {
        return std::ptr::null_mut();
    }
    let buffer = &*(handle as usize as *const crate::composing_buffer::ComposingBuffer);
    match buffer.raw_romaji_if_pure_at_end() {
        Some(raw) => composing_c_string(&raw),
        None => std::ptr::null_mut(),
    }
}

/// # Safety
/// `handle` must be valid. Free returned string with `zerocon_engine_free`.
#[no_mangle]
pub unsafe extern "C" fn zerocon_composing_export_swift_elements_json(handle: u64) -> *mut c_char {
    if handle == 0 {
        return composing_c_string("[]");
    }
    let buffer = &*(handle as usize as *const crate::composing_buffer::ComposingBuffer);
    composing_c_string(&export_swift_elements_json(buffer))
}

/// # Safety
/// `handle` must be valid; `prev_snap` may be 0 or a valid `TypoCorrectionSnapshot` handle.
#[no_mangle]
pub unsafe extern "C" fn zerocon_composing_apply_correction(
    handle: u64,
    surface: *const c_char,
    prev_snap: u64,
    is_refinement: bool,
) -> u64 {
    if handle == 0 || surface.is_null() {
        return 0;
    }
    let Ok(surface_str) = CStr::from_ptr(surface).to_str() else {
        return 0;
    };
    let buffer = &mut *(handle as usize as *mut crate::composing_buffer::ComposingBuffer);
    let prev = if prev_snap == 0 {
        None
    } else {
        Some(&*(prev_snap as usize as *const crate::composing_buffer::TypoCorrectionSnapshot))
    };
    let snap = buffer.apply_correction(surface_str, prev, is_refinement);
    Box::into_raw(Box::new(snap)) as usize as u64
}

/// # Safety
/// `snap` must be 0 or a valid `TypoCorrectionSnapshot` handle, freed once.
#[no_mangle]
pub unsafe extern "C" fn zerocon_composing_snap_free(snap: u64) {
    if snap != 0 {
        drop(Box::from_raw(
            snap as usize as *mut crate::composing_buffer::TypoCorrectionSnapshot,
        ));
    }
}

/// # Safety
/// `handle` and `snap` must be valid.
#[no_mangle]
pub unsafe extern "C" fn zerocon_composing_has_intact_prefix(handle: u64, snap: u64) -> bool {
    if handle == 0 || snap == 0 {
        return false;
    }
    let buffer = &*(handle as usize as *const crate::composing_buffer::ComposingBuffer);
    let snapshot = &*(snap as usize as *const crate::composing_buffer::TypoCorrectionSnapshot);
    buffer.has_intact_applied_prefix(snapshot)
}

/// # Safety
/// `handle` and `snap` must be valid. Returns a new `ComposingBuffer` handle (or 0 if prefix is not intact).
#[no_mangle]
pub unsafe extern "C" fn zerocon_composing_build_differential_revert(
    handle: u64,
    snap: u64,
    out_orig_chars: *mut i32,
    out_applied_chars: *mut i32,
    out_trailing_chars: *mut i32,
) -> u64 {
    if handle == 0 || snap == 0 {
        return 0;
    }
    let buffer = &*(handle as usize as *const crate::composing_buffer::ComposingBuffer);
    let snapshot = &*(snap as usize as *const crate::composing_buffer::TypoCorrectionSnapshot);
    let Some(reverted) = buffer.build_differential_revert(snapshot) else {
        return 0;
    };
    if !out_orig_chars.is_null() {
        *out_orig_chars = reverted.original_prefix_char_count as i32;
    }
    if !out_applied_chars.is_null() {
        *out_applied_chars = reverted.applied_prefix_char_count as i32;
    }
    if !out_trailing_chars.is_null() {
        *out_trailing_chars = reverted.trailing_char_count as i32;
    }
    Box::into_raw(Box::new(reverted.buffer)) as usize as u64
}

/// # Safety
/// `handle` and `snap` must be valid.
#[no_mangle]
pub unsafe extern "C" fn zerocon_composing_revert_correction(
    handle: u64,
    snap: u64,
    edited_after_apply: bool,
) -> bool {
    if handle == 0 || snap == 0 {
        return false;
    }
    let buffer = &mut *(handle as usize as *mut crate::composing_buffer::ComposingBuffer);
    let snapshot = &*(snap as usize as *const crate::composing_buffer::TypoCorrectionSnapshot);
    buffer.revert_correction(snapshot, edited_after_apply)
}

fn parse_token_logit_margins(raw: &str) -> Vec<crate::conversion_policy::TokenLogitMargin> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let mut margins = Vec::new();
    let mut prev_end = 0u32;
    for entry in trimmed.split(',').take(128) {
        let Some((end_str, milli_str)) = entry.split_once(':') else {
            return Vec::new();
        };
        let (Ok(byte_end), Ok(margin_milli)) = (end_str.parse::<u32>(), milli_str.parse::<u32>())
        else {
            return Vec::new();
        };
        if byte_end <= prev_end {
            return Vec::new();
        }
        prev_end = byte_end;
        margins.push(crate::conversion_policy::TokenLogitMargin {
            byte_end,
            margin_milli,
        });
    }
    margins
}

#[cfg(test)]
mod tests {
    #[test]
    fn composing_buffer_primitive_c_abi_roundtrip_and_differential_revert() {
        unsafe {
            let h = super::zerocon_composing_new();
            assert_ne!(h, 0);

            let s1 = CString::new("an").unwrap();
            let r1 = super::zerocon_composing_insert_str(h, s1.as_ptr(), 0);
            assert_eq!(CStr::from_ptr(r1).to_str().unwrap(), "あn");
            super::zerocon_engine_free(r1);

            let r2 = super::zerocon_composing_insert_char(h, 'A' as u32, 1);
            assert_eq!(CStr::from_ptr(r2).to_str().unwrap(), "あんA");
            super::zerocon_engine_free(r2);

            let s3 = CString::new("wosaiyousuru").unwrap();
            let r3 = super::zerocon_composing_insert_str(h, s3.as_ptr(), 0);
            assert_eq!(CStr::from_ptr(r3).to_str().unwrap(), "あんAをさいようする");
            super::zerocon_engine_free(r3);

            let elements_ptr = super::zerocon_composing_export_swift_elements_json(h);
            let elements_json = CStr::from_ptr(elements_ptr).to_str().unwrap().to_owned();
            super::zerocon_engine_free(elements_ptr);
            assert!(elements_json.contains("\"separator\":true"));
            assert!(elements_json.contains("\"text\":\"A\""));

            // Apply correction, type trailing text, verify differential revert
            let corr = CString::new("あな").unwrap();
            let snap = super::zerocon_composing_apply_correction(h, corr.as_ptr(), 0, false);
            assert_ne!(snap, 0);
            assert!(super::zerocon_composing_has_intact_prefix(h, snap));

            let r4 = super::zerocon_composing_insert_char(h, 'B' as u32, 1);
            assert_eq!(CStr::from_ptr(r4).to_str().unwrap(), "あなB");
            super::zerocon_engine_free(r4);

            let mut orig_chars = 0;
            let mut applied_chars = 0;
            let mut trailing_chars = 0;
            let rev_h = super::zerocon_composing_build_differential_revert(
                h,
                snap,
                &mut orig_chars,
                &mut applied_chars,
                &mut trailing_chars,
            );
            assert_ne!(rev_h, 0);
            assert_eq!(applied_chars, 2);
            assert_eq!(trailing_chars, 1);
            let rev_txt = super::zerocon_composing_convert_target(rev_h);
            assert_eq!(
                CStr::from_ptr(rev_txt).to_str().unwrap(),
                "あんAをさいようするB"
            );
            super::zerocon_engine_free(rev_txt);

            assert!(super::zerocon_composing_revert_correction(h, snap, true));
            let after_rev = super::zerocon_composing_convert_target(h);
            assert_eq!(
                CStr::from_ptr(after_rev).to_str().unwrap(),
                "あんAをさいようするB"
            );
            super::zerocon_engine_free(after_rev);

            super::zerocon_composing_snap_free(snap);
            super::zerocon_composing_free(rev_h);
            super::zerocon_composing_free(h);
        }
    }

    use super::*;
    use std::sync::{Arc, Mutex};

    #[test]
    fn set_vocabulary_accepts_10000_entries_and_rejects_10001_without_mutation() {
        let _guard = ai_assist::USER_DICTIONARY_TEST_LOCK.lock().unwrap();
        let mut entries: Vec<_> = (0..10_000)
            .map(|index| json!({"reading": format!("てすとじしょ{index}"), "word": format!("語{index}")}))
            .collect();
        assert_eq!(
            dispatch(&json!({"op":"setVocabulary","entries":entries}).to_string()),
            Ok(Value::Null)
        );
        assert_eq!(
            ai_assist::find_indexed_surface("てすとじしょ9999").as_deref(),
            Some("語9999")
        );
        entries.push(json!({"reading":"てすとじしょ10000","word":"語10000"}));
        assert!(dispatch(&json!({"op":"setVocabulary","entries":entries}).to_string()).is_err());
        assert_eq!(
            ai_assist::find_indexed_surface("てすとじしょ9999").as_deref(),
            Some("語9999")
        );
        assert!(ai_assist::find_indexed_surface("てすとじしょ10000").is_none());
        dispatch(r#"{"op":"setVocabulary","entries":[]}"#).unwrap();
    }

    struct Fixture(Arc<Mutex<Vec<Value>>>, u64);
    impl runtime::CompletionBackend for Fixture {
        fn revision(&self) -> u64 {
            self.1
        }
        fn complete(&self, _: u16, _: &str, _: &Value, _: u64) -> Option<Value> {
            let mut replies = self.0.lock().unwrap();
            if replies.is_empty() {
                None
            } else {
                Some(replies.remove(0))
            }
        }
    }

    #[test]
    fn native_prediction_runs_the_windows_two_stage_pipeline() {
        let _guard = ai_assist::prediction::tests::MODEL_TEST_LOCK
            .lock()
            .unwrap();
        ai_assist::prediction::clear_cache();
        let replies = Arc::new(Mutex::new(vec![
            json!({"content":"デス。"}),
            json!({"content":"新しい共通試験です。"}),
        ]));
        let result = runtime::with_backend(Box::new(Fixture(replies.clone(), 1)), || dispatch(
            r#"{"op":"prediction","input":"あたらしいきょうつうしけん","baseline":"新しい共通試験","context":"独立した試験"}"#
        )).unwrap();
        assert_eq!(result["continuation"], "です。");
        assert!(replies.lock().unwrap().is_empty());
        // Identical input after a model switch must run inference again.
        let replacement = Arc::new(Mutex::new(vec![
            json!({"content":"デシタ。"}),
            json!({"content":"新しい共通試験でした。"}),
        ]));
        let result = runtime::with_backend(Box::new(Fixture(replacement.clone(), 2)), || dispatch(
            r#"{"op":"prediction","input":"あたらしいきょうつうしけん","baseline":"新しい共通試験","context":"独立した試験"}"#
        )).unwrap();
        assert_eq!(result["continuation"], "でした。");
        assert!(replacement.lock().unwrap().is_empty());
    }

    #[test]
    fn prediction_uses_the_corrected_reading_issued_with_the_normal_candidate() {
        let _guard = ai_assist::prediction::tests::MODEL_TEST_LOCK
            .lock()
            .unwrap();
        ai_assist::prediction::clear_cache();
        struct Capturing(Arc<Mutex<Vec<Value>>>);
        impl runtime::CompletionBackend for Capturing {
            fn read_learning(&self) -> bool {
                false
            }
            fn complete(&self, _: u16, _: &str, body: &Value, _: u64) -> Option<Value> {
                let mut calls = self.0.lock().unwrap();
                calls.push(body.clone());
                Some(if calls.len() == 1 {
                    json!({"content": "デス。"})
                } else {
                    json!({"content": "新しい共通試験です。"})
                })
            }
        }
        let calls = Arc::new(Mutex::new(Vec::new()));
        let result = runtime::with_backend(Box::new(Capturing(calls.clone())), || dispatch(
            r#"{"op":"prediction","input":"あたらしいきょうつうしけな","baselineReading":"あたらしいきょうつうしけん","baseline":"新しい共通試験"}"#
        )).unwrap();
        assert_eq!(result["continuation"], "です。");
        let calls = calls.lock().unwrap();
        assert_eq!(calls.len(), 2);
        assert!(calls[0]["prompt"]
            .as_str()
            .unwrap()
            .ends_with("アタラシイキョウツウシケン"));
        assert!(calls[1]["prompt"]
            .as_str()
            .unwrap()
            .contains("アタラシイキョウツウシケンデス。"));
    }

    #[test]
    fn native_bridge_publishes_the_shared_input_policy() {
        let policy = dispatch(r#"{"op":"inputPolicy"}"#).unwrap();
        assert_eq!(
            policy["version"],
            crate::conversion_policy::INPUT_POLICY_VERSION
        );
        assert_eq!(
            policy["immediateCommit"],
            crate::conversion_policy::IMMEDIATE_COMMIT_CHARS
        );
        assert_eq!(
            policy["punctuation"].as_array().unwrap().len(),
            crate::conversion_policy::PUNCTUATION_FOR_READING.len()
        );
        assert_eq!(
            policy["symbolFullwidth"].as_array().unwrap().len(),
            crate::conversion_policy::CHARACTER_WIDTH_SYMBOL_DEFAULTS.len()
        );
        let at = policy["symbolFullwidth"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["symbol"] == "@")
            .unwrap();
        assert_eq!(at["fullwidth"], false);
    }

    struct HostedRepair(Value, Value);
    impl runtime::CompletionBackend for HostedRepair {
        fn read_learning(&self) -> bool {
            false
        }
        fn allow_native_worker(&self) -> bool {
            true
        }
        fn keyboard_repair(&self, _: &str, input: &str, _: &str, _: u64) -> Option<Option<Value>> {
            assert_eq!(input, "ああた");
            Some(Some(self.0.clone()))
        }
        fn complete(&self, _: u16, _: &str, _: &Value, _: u64) -> Option<Value> {
            Some(self.1.clone())
        }
    }

    #[test]
    fn hosted_keyboard_repair_replaces_the_worker_process() {
        // Reading validation needs no dictionary; a hosted answer is gated by the
        // same observed-input and gain >= 37 rules as the Windows worker.
        let strong =
            json!({"observed":"ああた","reading":"あした","alt_reading":"あさた","gain":40.0});
        let ask = |reply: Value| {
            runtime::with_backend(Box::new(HostedRepair(reply, Value::Null)), || {
                ai_assist::keyboard_hybrid::repair_readings("", "ああた", "", false)
            })
        };
        assert_eq!(
            ask(strong),
            Some(vec!["あした".to_string(), "あさた".to_string()])
        );
        for weak in [
            json!({"observed":"ああた"}),
            json!({"observed":"ああた","reading":"あした","gain":36.0}),
        ] {
            assert_eq!(ask(weak.clone()), Some(vec![]), "{weak}");
        }
        // An answer for a different observed input is stale and discarded.
        assert_eq!(
            ask(json!({"observed":"あした","reading":"あしだ","gain":50.0})),
            None
        );
    }

    #[test]
    fn native_bridge_rejects_oversized_and_unknown_requests() {
        assert!(
            dispatch(&json!({"op":"correction","input":"あ".repeat(513)}).to_string()).is_err()
        );
        assert!(dispatch(r#"{"op":"unknown"}"#).is_err());
    }

    // Learning dispatch reads and writes one process-wide store, so tests that
    // touch it must not interleave with each other.
    fn learning_test_lock() -> std::sync::MutexGuard<'static, ()> {
        static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    #[test]
    fn native_bridge_forgets_only_the_requested_typo() {
        let _guard = learning_test_lock();
        // The learning file is shared process state, so this test drives the
        // dispatch contract rather than assuming an empty store.
        let learn = json!({
            "op": "learn",
            "input": "ぶりっじけんしょう",
            "baseline": "ブリッジ検証"
        });
        assert_eq!(dispatch(&learn.to_string()).unwrap()["saved"], true);

        let forget = json!({
            "op": "forget",
            "input": "ぶりっじけんしょう",
            "baseline": "ブリッジ検証"
        });
        assert_eq!(dispatch(&forget.to_string()).unwrap()["forgot"], true);
        // A second removal has nothing left to delete.
        assert_eq!(dispatch(&forget.to_string()).unwrap()["forgot"], false);

        let stats = dispatch(r#"{"op":"learningStats"}"#).unwrap();
        assert!(stats["typoCount"].is_u64());
    }

    #[test]
    fn native_bridge_requires_the_exact_surface_to_forget() {
        let _guard = learning_test_lock();
        let learn = json!({
            "op": "learn",
            "input": "ぶりっじけんしょう",
            "baseline": "ブリッジ検証"
        });
        assert_eq!(dispatch(&learn.to_string()).unwrap()["saved"], true);
        let wrong = json!({
            "op": "forget",
            "input": "ぶりっじけんしょう",
            "baseline": "別の表記"
        });
        assert_eq!(dispatch(&wrong.to_string()).unwrap()["forgot"], false);
        let correct = json!({
            "op": "forget",
            "input": "ぶりっじけんしょう",
            "baseline": "ブリッジ検証"
        });
        assert_eq!(dispatch(&correct.to_string()).unwrap()["forgot"], true);
    }

    #[test]
    fn native_bridge_forgets_all_typos() {
        let _guard = learning_test_lock();
        dispatch(&json!({"op":"learn","input":"ぜんぶけす","baseline":"全部消す"}).to_string())
            .unwrap();
        assert_eq!(dispatch(r#"{"op":"forgetAll"}"#).unwrap()["forgot"], true);
        assert_eq!(
            dispatch(r#"{"op":"learningStats"}"#).unwrap()["typoCount"],
            0
        );
        // Nothing left to clear.
        assert_eq!(dispatch(r#"{"op":"forgetAll"}"#).unwrap()["forgot"], false);
    }

    #[test]
    fn native_bridge_english_learning_follows_gboard_rules_and_forgets() {
        let _guard = learning_test_lock();
        dispatch(r#"{"op":"englishForgetAll"}"#).unwrap();
        assert_eq!(
            dispatch(r#"{"op":"learningStats"}"#).unwrap()["englishCount"],
            0
        );

        // OOV direct commit once -> pending only, not promoted.
        let first = dispatch(
            &json!({
                "op": "englishRecord",
                "prefix": "ZeroConvert",
                "word": "ZeroConvert",
                "explicitSelection": false,
                "inDictionary": false
            })
            .to_string(),
        )
        .unwrap();
        assert_eq!(first["saved"], true);
        assert_eq!(
            dispatch(r#"{"op":"learningStats"}"#).unwrap()["englishCount"],
            0
        );

        // Second direct commit promotes OOV.
        dispatch(
            &json!({
                "op": "englishRecord",
                "prefix": "ZeroConvert",
                "word": "ZeroConvert",
                "explicitSelection": false,
                "inDictionary": false
            })
            .to_string(),
        )
        .unwrap();
        assert_eq!(
            dispatch(r#"{"op":"learningStats"}"#).unwrap()["englishCount"],
            1
        );

        // Explicit selection and dictionary direct commit promote immediately.
        dispatch(
            &json!({
                "op": "englishRecord",
                "prefix": "hel",
                "word": "hello",
                "explicitSelection": true,
                "inDictionary": true
            })
            .to_string(),
        )
        .unwrap();
        assert_eq!(
            dispatch(r#"{"op":"learningStats"}"#).unwrap()["englishCount"],
            2
        );

        let suggest_on = dispatch(
            &json!({
                "op": "englishSuggest",
                "input": "Zero",
                "limit": 8,
                "readLearning": true
            })
            .to_string(),
        )
        .unwrap();
        assert_eq!(suggest_on["suggestions"][0]["text"], "ZeroConvert");
        assert_eq!(suggest_on["suggestions"][0]["learned"], true);
        assert_eq!(suggest_on["promotedPrefix"], false);

        let suggest_exact = dispatch(
            &json!({
                "op": "englishSuggest",
                "input": "ZeroConvert",
                "limit": 8,
                "readLearning": true
            })
            .to_string(),
        )
        .unwrap();
        assert_eq!(suggest_exact["promotedPrefix"], true);

        let suggest_off = dispatch(
            &json!({
                "op": "englishSuggest",
                "input": "Zero",
                "limit": 8,
                "readLearning": false
            })
            .to_string(),
        )
        .unwrap();
        assert!(suggest_off["suggestions"].as_array().unwrap().is_empty());
        assert_eq!(suggest_off["promotedPrefix"], false);

        let promoted = dispatch(r#"{"op":"englishPromotedWords","readLearning":true}"#).unwrap();
        assert!(promoted["words"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "ZeroConvert"));

        // Forget removes the requested word only.
        assert_eq!(
            dispatch(
                &json!({"op":"englishForget","word":"ZeroConvert","prefix":"Zero"}).to_string()
            )
            .unwrap()["forgot"],
            true
        );
        assert_eq!(
            dispatch(r#"{"op":"learningStats"}"#).unwrap()["englishCount"],
            1
        );

        // Forget all clears remaining entries.
        assert_eq!(
            dispatch(r#"{"op":"englishForgetAll"}"#).unwrap()["forgot"],
            true
        );
        assert_eq!(
            dispatch(r#"{"op":"learningStats"}"#).unwrap()["englishCount"],
            0
        );
        assert_eq!(
            dispatch(r#"{"op":"englishForgetAll"}"#).unwrap()["forgot"],
            false
        );
    }

    #[test]
    fn native_bridge_records_and_suggests_email_domains() {
        let _guard = learning_test_lock();
        dispatch(r#"{"op":"englishForgetAll"}"#).unwrap();

        // OOV custom domain requires 2 direct commits before promotion.
        dispatch(
            &json!({
                "op": "englishRecord",
                "prefix": "@example.co.jp",
                "word": "@example.co.jp",
                "explicitSelection": false,
                "inDictionary": false
            })
            .to_string(),
        )
        .unwrap();
        assert_eq!(
            dispatch(r#"{"op":"learningStats"}"#).unwrap()["englishCount"],
            0
        );

        dispatch(
            &json!({
                "op": "englishRecord",
                "prefix": "@example.co.jp",
                "word": "@example.co.jp",
                "explicitSelection": false,
                "inDictionary": false
            })
            .to_string(),
        )
        .unwrap();
        assert_eq!(
            dispatch(r#"{"op":"learningStats"}"#).unwrap()["englishCount"],
            1
        );

        let suggested = dispatch(
            &json!({
                "op": "englishSuggest",
                "input": "@ex",
                "limit": 8,
                "readLearning": true
            })
            .to_string(),
        )
        .unwrap();
        assert_eq!(suggested["suggestions"][0]["text"], "@example.co.jp");
        assert_eq!(suggested["suggestions"][0]["learned"], true);

        assert_eq!(
            dispatch(
                &json!({"op":"englishForget","word":"@example.co.jp","prefix":"@ex"}).to_string()
            )
            .unwrap()["forgot"],
            true
        );
        dispatch(r#"{"op":"englishForgetAll"}"#).unwrap();
    }

    #[test]
    fn correction_forwards_raw_and_touch_hints_to_keyboard_repair() {
        #[derive(Default)]
        struct Capture {
            seen: Vec<Value>,
        }
        unsafe extern "C" fn mock_complete(
            ctx: *mut c_void,
            _prediction_port: bool,
            payload: *const c_char,
            _timeout_ms: u64,
        ) -> *mut c_char {
            let state = &mut *(ctx as *mut Capture);
            let req = CStr::from_ptr(payload).to_str().unwrap();
            let parsed: Value = serde_json::from_str(req).unwrap();
            let is_repair = parsed.get("keyboard_repair").is_some();
            state.seen.push(parsed);
            if is_repair {
                CString::new(r#"{"observed":"pもってる","reading":"おもってる","gain":65.0}"#)
                    .unwrap()
                    .into_raw()
            } else {
                std::ptr::null_mut()
            }
        }
        unsafe extern "C" fn mock_release(_ctx: *mut c_void, ptr: *mut c_char) {
            if !ptr.is_null() {
                drop(CString::from_raw(ptr));
            }
        }
        let mut capture = Capture::default();
        let req = CString::new(
            json!({
                "op": "correction",
                "context": "それ",
                "input": "pもってる",
                "baseline": "P持ってる",
                "raw": "pmotteru",
                "touchHints": "0:o=0.85,l=0.30"
            })
            .to_string(),
        )
        .unwrap();
        let reply_ptr = unsafe {
            zerocon_assist_request(
                req.as_ptr(),
                mock_complete,
                mock_release,
                (&mut capture as *mut Capture).cast(),
            )
        };
        let reply: Value = unsafe {
            let text = CStr::from_ptr(reply_ptr).to_str().unwrap().to_owned();
            zerocon_engine_free(reply_ptr);
            serde_json::from_str(&text).unwrap()
        };
        let repair_req = capture
            .seen
            .iter()
            .find(|v| v.get("keyboard_repair").is_some())
            .expect("expected keyboard_repair payload");
        assert_eq!(repair_req["raw"], "pmotteru");
        assert_eq!(repair_req["touch"], "0:o=0.85,l=0.30");
        assert_eq!(repair_req["input"], "pもってる");
        assert_eq!(reply["text"], "おもってる");
    }

    #[test]
    fn correction_rejects_oversized_raw_or_touch_hints() {
        let too_long_raw = json!({
            "op": "correction",
            "input": "おもってる",
            "baseline": "思ってる",
            "raw": "a".repeat(257),
        })
        .to_string();
        assert!(dispatch(&too_long_raw).is_err());

        let too_long_touch = json!({
            "op": "correction",
            "input": "おもってる",
            "baseline": "思ってる",
            "touchHints": "x".repeat(4097),
        })
        .to_string();
        assert!(dispatch(&too_long_touch).is_err());

        let bad_mode = json!({
            "op": "correction",
            "input": "おもってる",
            "baseline": "思ってる",
            "inputMode": "12key_unknown",
        })
        .to_string();
        assert!(dispatch(&bad_mode).is_err());
    }

    #[test]
    fn correction_forwards_flick_toggle_mode_and_v2_observations() {
        #[derive(Default)]
        struct Capture {
            seen: Vec<Value>,
        }
        unsafe extern "C" fn mock_complete(
            ctx: *mut c_void,
            _prediction_port: bool,
            payload: *const c_char,
            _timeout_ms: u64,
        ) -> *mut c_char {
            let state = &mut *(ctx as *mut Capture);
            let req = CStr::from_ptr(payload).to_str().unwrap();
            let parsed: Value = serde_json::from_str(req).unwrap();
            let is_repair = parsed.get("keyboard_repair").is_some();
            state.seen.push(parsed);
            if is_repair {
                CString::new(r#"{"observed":"おはゆう","reading":"おはよう","gain":72.0}"#)
                    .unwrap()
                    .into_raw()
            } else {
                std::ptr::null_mut()
            }
        }
        unsafe extern "C" fn mock_release(_ctx: *mut c_void, ptr: *mut c_char) {
            if !ptr.is_null() {
                drop(CString::from_raw(ptr));
            }
        }
        let mut capture = Capture::default();
        let req = CString::new(
            json!({
                "op": "correction",
                "context": "おはようございます",
                "input": "おはゆう",
                "baseline": "お早う",
                "touchHints": "v2;0:t,50,50,0,0;1:c,92,50,0,0",
                "inputMode": "flick_toggle"
            })
            .to_string(),
        )
        .unwrap();
        let reply_ptr = unsafe {
            zerocon_assist_request(
                req.as_ptr(),
                mock_complete,
                mock_release,
                (&mut capture as *mut Capture).cast(),
            )
        };
        let reply: Value = unsafe {
            let text = CStr::from_ptr(reply_ptr).to_str().unwrap().to_owned();
            zerocon_engine_free(reply_ptr);
            serde_json::from_str(&text).unwrap()
        };
        let repair_req = capture
            .seen
            .iter()
            .find(|v| v.get("keyboard_repair").is_some())
            .expect("expected keyboard_repair payload");
        assert_eq!(repair_req["mode"], "flick_toggle");
        assert_eq!(repair_req["touch"], "v2;0:t,50,50,0,0;1:c,92,50,0,0");
        assert_eq!(reply["text"], "おはよう");
    }

    #[test]
    fn correction_forwards_flick_mode_and_utf8_touch_hints() {
        #[derive(Default)]
        struct Capture {
            seen: Vec<Value>,
        }
        unsafe extern "C" fn mock_complete(
            ctx: *mut c_void,
            _prediction_port: bool,
            payload: *const c_char,
            _timeout_ms: u64,
        ) -> *mut c_char {
            let state = &mut *(ctx as *mut Capture);
            let req = CStr::from_ptr(payload).to_str().unwrap();
            let parsed: Value = serde_json::from_str(req).unwrap();
            let is_repair = parsed.get("keyboard_repair").is_some();
            state.seen.push(parsed);
            if is_repair {
                CString::new(r#"{"observed":"あきがとう","reading":"ありがとう","gain":72.0}"#)
                    .unwrap()
                    .into_raw()
            } else {
                std::ptr::null_mut()
            }
        }
        unsafe extern "C" fn mock_release(_ctx: *mut c_void, ptr: *mut c_char) {
            if !ptr.is_null() {
                drop(CString::from_raw(ptr));
            }
        }
        let mut capture = Capture::default();
        let req = CString::new(
            json!({
                "op": "correction",
                "context": "いつも",
                "input": "あきがとう",
                "baseline": "飽きがとう",
                "touchHints": "1:き=0.82",
                "inputMode": "flick"
            })
            .to_string(),
        )
        .unwrap();
        let reply_ptr = unsafe {
            zerocon_assist_request(
                req.as_ptr(),
                mock_complete,
                mock_release,
                (&mut capture as *mut Capture).cast(),
            )
        };
        let reply: Value = unsafe {
            let text = CStr::from_ptr(reply_ptr).to_str().unwrap().to_owned();
            zerocon_engine_free(reply_ptr);
            serde_json::from_str(&text).unwrap()
        };
        let repair_req = capture
            .seen
            .iter()
            .find(|v| v.get("keyboard_repair").is_some())
            .expect("expected keyboard_repair payload");
        assert_eq!(repair_req["mode"], "flick");
        assert_eq!(repair_req["touch"], "1:き=0.82");
        assert_eq!(repair_req["input"], "あきがとう");
        assert_eq!(reply["text"], "ありがとう");
    }

    #[test]
    fn correction_forwards_qwerty_dash_raw_and_touch_hints() {
        #[derive(Default)]
        struct Capture {
            seen: Vec<Value>,
        }
        unsafe extern "C" fn mock_complete(
            ctx: *mut c_void,
            _prediction_port: bool,
            payload: *const c_char,
            _timeout_ms: u64,
        ) -> *mut c_char {
            let state = &mut *(ctx as *mut Capture);
            let req = CStr::from_ptr(payload).to_str().unwrap();
            let parsed: Value = serde_json::from_str(req).unwrap();
            let is_repair = parsed.get("keyboard_repair").is_some();
            state.seen.push(parsed);
            if is_repair {
                CString::new(r#"{"observed":"ーあそこん","reading":"ぱそこん","gain":84.0}"#)
                    .unwrap()
                    .into_raw()
            } else {
                std::ptr::null_mut()
            }
        }
        unsafe extern "C" fn mock_release(_ctx: *mut c_void, ptr: *mut c_char) {
            if !ptr.is_null() {
                drop(CString::from_raw(ptr));
            }
        }
        let mut capture = Capture::default();
        let req = CString::new(
            json!({
                "op": "correction",
                "context": "",
                "input": "ーあそこん",
                "baseline": "ーアソコン",
                "raw": "-asokon",
                "touchHints": "0:p=0.85,l=0.35",
                "inputMode": "qwerty"
            })
            .to_string(),
        )
        .unwrap();
        let reply_ptr = unsafe {
            zerocon_assist_request(
                req.as_ptr(),
                mock_complete,
                mock_release,
                (&mut capture as *mut Capture).cast(),
            )
        };
        let reply: Value = unsafe {
            let text = CStr::from_ptr(reply_ptr).to_str().unwrap().to_owned();
            zerocon_engine_free(reply_ptr);
            serde_json::from_str(&text).unwrap()
        };
        let repair_req = capture
            .seen
            .iter()
            .find(|v| v.get("keyboard_repair").is_some())
            .expect("expected keyboard_repair payload");
        assert_eq!(repair_req["mode"], "qwerty");
        assert_eq!(repair_req["raw"], "-asokon");
        assert_eq!(repair_req["touch"], "0:p=0.85,l=0.35");
        assert_eq!(repair_req["input"], "ーあそこん");
        assert_eq!(reply["text"], "ぱそこん");
    }

    #[test]
    fn correction_sets_auto_apply_from_plan_b_channel_confidence() {
        let _dict_guard = ai_assist::USER_DICTIONARY_TEST_LOCK.lock().unwrap();
        unsafe extern "C" fn mock_complete(
            ctx: *mut c_void,
            _prediction_port: bool,
            _payload: *const c_char,
            _timeout_ms: u64,
        ) -> *mut c_char {
            let reply = &*(ctx as *const CString);
            CString::new(reply.as_bytes()).unwrap().into_raw()
        }
        unsafe extern "C" fn mock_release(_ctx: *mut c_void, ptr: *mut c_char) {
            if !ptr.is_null() {
                drop(CString::from_raw(ptr));
            }
        }
        let call = |input: &str, baseline: &str, reply_json: &str| -> Value {
            let mock_reply = CString::new(reply_json).unwrap();
            let req = CString::new(
                json!({
                    "op": "correction",
                    "context": "",
                    "input": input,
                    "baseline": baseline,
                    "inputMode": "qwerty"
                })
                .to_string(),
            )
            .unwrap();
            let ptr = unsafe {
                zerocon_assist_request(
                    req.as_ptr(),
                    mock_complete,
                    mock_release,
                    (&mock_reply as *const CString).cast_mut().cast(),
                )
            };
            unsafe {
                let text = CStr::from_ptr(ptr).to_str().unwrap().to_owned();
                zerocon_engine_free(ptr);
                serde_json::from_str(&text).unwrap()
            }
        };

        // Non-tail clear repair (gain 72.0, no alt_reading) auto-applies under Plan B.
        let clear = call(
            "おせわになております",
            "お世話になております",
            r#"{"observed":"おせわになております","reading":"おせわになっております","gain":72.0}"#,
        );
        assert_eq!(clear["autoApply"], true);
        assert_eq!(clear["relevance"], 100);

        // Contested non-tail repair (has alt_reading with gain 72.0 < 95.0) stays manual proposal.
        let contested = call(
            "おせわになております",
            "お世話になております",
            r#"{"observed":"おせわになております","reading":"おせわになっております","alt_reading":"おせわにないております","gain":72.0}"#,
        );
        assert_eq!(contested["autoApply"], false);
        assert_eq!(contested["relevance"], 30);

        // Tail edit with gain 72.0 < 90.0 stays manual proposal.
        let tail = call(
            "おねがいすます",
            "お願いすます",
            r#"{"observed":"おねがいすます","reading":"おねがいします","gain":72.0}"#,
        );
        // Wait: "おねがいすます" vs "おねがいします" does NOT touch the very last char ('す' == 'す')!
        assert_eq!(tail["autoApply"], true);

        let real_tail = call(
            "おねがいしまし",
            "お願いしまし",
            r#"{"observed":"おねがいしまし","reading":"おねがいします","gain":72.0}"#,
        );
        assert_eq!(real_tail["autoApply"], false);
        assert_eq!(real_tail["relevance"], 30);
    }

    #[test]
    fn correction_respects_auto_correction_strength_parameter() {
        let _dict_guard = ai_assist::USER_DICTIONARY_TEST_LOCK.lock().unwrap();
        unsafe extern "C" fn mock_complete(
            ctx: *mut c_void,
            _prediction_port: bool,
            _payload: *const c_char,
            _timeout_ms: u64,
        ) -> *mut c_char {
            let reply = &*(ctx as *const CString);
            CString::new(reply.as_bytes()).unwrap().into_raw()
        }
        unsafe extern "C" fn mock_release(_ctx: *mut c_void, ptr: *mut c_char) {
            if !ptr.is_null() {
                drop(CString::from_raw(ptr));
            }
        }
        let call_with_strength = |strength: &str, reply_json: &str| -> Value {
            let mock_reply = CString::new(reply_json).unwrap();
            let req = CString::new(
                json!({
                    "op": "correction",
                    "context": "",
                    "input": "おせわになております",
                    "baseline": "お世話になております",
                    "inputMode": "qwerty",
                    "autoCorrectionStrength": strength,
                })
                .to_string(),
            )
            .unwrap();
            let ptr = unsafe {
                zerocon_assist_request(
                    req.as_ptr(),
                    mock_complete,
                    mock_release,
                    (&mock_reply as *const CString).cast_mut().cast(),
                )
            };
            unsafe {
                let text = CStr::from_ptr(ptr).to_str().unwrap().to_owned();
                zerocon_engine_free(ptr);
                serde_json::from_str(&text).unwrap()
            }
        };

        // gain 67.0 without alt_reading: conservative (>=70.0) stays manual; standard (>=65.0) and aggressive (>=55.0) auto-apply.
        let reply_67 =
            r#"{"observed":"おせわになております","reading":"おせわになっております","gain":67.0}"#;
        assert_eq!(call_with_strength("off", reply_67)["autoApply"], false);
        assert_eq!(
            call_with_strength("conservative", reply_67)["autoApply"],
            false
        );
        assert_eq!(call_with_strength("standard", reply_67)["autoApply"], true);
        assert_eq!(
            call_with_strength("aggressive", reply_67)["autoApply"],
            true
        );

        // Contested gain 72.0: only aggressive auto-applies; off/conservative/standard stay manual.
        let reply_alt_72 = r#"{"observed":"おせわになております","reading":"おせわになっております","alt_reading":"おせわにないております","gain":72.0}"#;
        assert_eq!(call_with_strength("off", reply_alt_72)["autoApply"], false);
        assert_eq!(
            call_with_strength("conservative", reply_alt_72)["autoApply"],
            false
        );
        assert_eq!(
            call_with_strength("standard", reply_alt_72)["autoApply"],
            false
        );
        assert_eq!(
            call_with_strength("aggressive", reply_alt_72)["autoApply"],
            true
        );

        // Dictionary-dominated gain with negative LM delta stays manual across all strengths.
        let reply_neg_lm = r#"{"observed":"おせわになております","reading":"おせわになっております","gain":160.0,"lm_delta":-15.0,"lm_mean_delta":-0.84,"orig_min_tok_lp":-10.5}"#;
        for strength in ["off", "conservative", "standard", "aggressive"] {
            assert_eq!(
                call_with_strength(strength, reply_neg_lm)["autoApply"],
                false,
                "negative lm_delta must block auto-apply for {strength}"
            );
        }

        // Contested high gain without clear_lead stays manual in standard/conservative, but auto-applies with clear_lead.
        let reply_alt_no_lead = r#"{"observed":"おせわになております","reading":"おせわになっております","alt_reading":"おせわにないております","gain":105.0,"lm_delta":13.0,"lm_mean_delta":1.1,"orig_min_tok_lp":-9.0}"#;
        assert_eq!(
            call_with_strength("standard", reply_alt_no_lead)["autoApply"],
            false
        );
        assert_eq!(
            call_with_strength("conservative", reply_alt_no_lead)["autoApply"],
            false
        );
        let reply_alt_with_lead = r#"{"observed":"おせわになております","reading":"おせわになっております","alt_reading":"おせわにないております","clear_lead":true,"gain":105.0,"lm_delta":13.0,"lm_mean_delta":1.1,"orig_min_tok_lp":-9.0}"#;
        assert_eq!(
            call_with_strength("standard", reply_alt_with_lead)["autoApply"],
            true
        );
        assert_eq!(
            call_with_strength("conservative", reply_alt_with_lead)["autoApply"],
            true
        );
    }

    #[test]
    fn correction_promotes_mistyped_english_word_as_top_candidate_via_bridge() {
        let _dict_guard = ai_assist::USER_DICTIONARY_TEST_LOCK.lock().unwrap();
        unsafe extern "C" fn mock_complete(
            ctx: *mut c_void,
            _prediction_port: bool,
            _payload: *const c_char,
            _timeout_ms: u64,
        ) -> *mut c_char {
            let reply = &*(ctx as *const CString);
            CString::new(reply.as_bytes()).unwrap().into_raw()
        }
        unsafe extern "C" fn mock_release(_ctx: *mut c_void, ptr: *mut c_char) {
            if !ptr.is_null() {
                drop(CString::from_raw(ptr));
            }
        }
        let reply = CString::new(
            r#"{"observed":"あんdろいd","orig_lm_mean":-4.71,"orig_min_tok_lp":-11.62,"orig_path_score":-89.8}"#,
        )
        .unwrap();
        let req = CString::new(
            json!({
                "op": "correction",
                "context": "",
                "input": "あんdろいd",
                "baseline": "案dロイd",
                "raw": "android",
                "inputMode": "qwerty"
            })
            .to_string(),
        )
        .unwrap();
        let ptr = unsafe {
            zerocon_assist_request(
                req.as_ptr(),
                mock_complete,
                mock_release,
                (&reply as *const CString).cast_mut().cast(),
            )
        };
        let parsed: Value = unsafe {
            let text = CStr::from_ptr(ptr).to_str().unwrap().to_owned();
            zerocon_engine_free(ptr);
            serde_json::from_str(&text).unwrap()
        };
        assert_eq!(parsed["text"], "Android");
        assert_eq!(parsed["promoteToTopCandidate"], true);
        assert_eq!(parsed["isEnglishFallback"], true);
        assert_eq!(parsed["autoApply"], false);
        assert_eq!(parsed["relevance"], 0);

        // Tier 2: pure-kana colliding English word (e.g. `youtube` -> `ようつべ`)
        // must NOT steal top candidate, and instead returns rank 3+ candidate without completions.
        let reply_t2 = CString::new(
            r#"{"observed":"ようつべ","orig_lm_mean":-2.1,"orig_min_tok_lp":-4.5,"orig_path_score":-8.2}"#,
        )
        .unwrap();
        let req_t2 = CString::new(
            json!({
                "op": "correction",
                "context": "",
                "input": "ようつべ",
                "baseline": "ようつべ",
                "raw": "youtube",
                "inputMode": "qwerty",
            })
            .to_string(),
        )
        .unwrap();
        let ptr_t2 = unsafe {
            zerocon_assist_request(
                req_t2.as_ptr(),
                mock_complete,
                mock_release,
                (&reply_t2 as *const CString).cast_mut().cast(),
            )
        };
        let parsed_t2: Value = unsafe {
            let text = CStr::from_ptr(ptr_t2).to_str().unwrap().to_owned();
            zerocon_engine_free(ptr_t2);
            serde_json::from_str(&text).unwrap()
        };
        assert_eq!(parsed_t2["text"], "YouTube");
        assert_eq!(parsed_t2["promoteToTopCandidate"], false);
        assert_eq!(parsed_t2["isEnglishFallback"], true);
        assert_eq!(parsed_t2["secondaryCandidates"], json!(["YouTube"]));
    }

    #[test]
    fn correction_forwards_qwerty_swipe_symbol_raw_and_hints_only_in_swipe_sym_mode() {
        let _dict_guard = ai_assist::USER_DICTIONARY_TEST_LOCK.lock().unwrap();
        let captured = std::sync::Arc::new(std::sync::Mutex::new(Vec::<Value>::new()));
        struct CaptureCtx {
            captured: std::sync::Arc<std::sync::Mutex<Vec<Value>>>,
            reply: CString,
        }
        unsafe extern "C" fn mock_complete(
            ctx: *mut c_void,
            _prediction_port: bool,
            payload: *const c_char,
            _timeout_ms: u64,
        ) -> *mut c_char {
            let state = &*(ctx as *const CaptureCtx);
            let req_text = CStr::from_ptr(payload).to_str().unwrap_or("");
            if let Ok(v) = serde_json::from_str::<Value>(req_text) {
                state.captured.lock().unwrap().push(v);
            }
            CString::new(state.reply.as_bytes()).unwrap().into_raw()
        }
        unsafe extern "C" fn mock_release(_ctx: *mut c_void, ptr: *mut c_char) {
            if !ptr.is_null() {
                drop(CString::from_raw(ptr));
            }
        }
        let ctx = CaptureCtx {
            captured: captured.clone(),
            reply: CString::new(
                r#"{"observed":"おh@よう","reading":"おはよう","gain":110.0,"lm_delta":14.0,"lm_mean_delta":1.2,"orig_min_tok_lp":-12.0}"#,
            )
            .unwrap(),
        };
        let req = CString::new(
            json!({
                "op": "correction",
                "context": "",
                "input": "おh@よう",
                "baseline": "おh@よう",
                "raw": "oh@you",
                "touchHints": "2:a=1.00",
                "inputMode": "qwerty_swipe_sym"
            })
            .to_string(),
        )
        .unwrap();
        let ptr = unsafe {
            zerocon_assist_request(
                req.as_ptr(),
                mock_complete,
                mock_release,
                (&ctx as *const CaptureCtx).cast_mut().cast(),
            )
        };
        unsafe { zerocon_engine_free(ptr) };
        let calls = captured.lock().unwrap();
        assert!(!calls.is_empty());
        assert_eq!(calls[0]["mode"], "qwerty_swipe_sym");
        assert_eq!(calls[0]["raw"], "oh@you");
        assert_eq!(calls[0]["touch"], "2:a=1.00");
    }

    #[test]
    fn correction_auto_refinement_and_revert_via_bridge_json() {
        let replies: Vec<Value> = vec![
            json!({"observed": "しゅてんします", "reading": "しゅってんします", "gain": 82.0}),
            json!({"observed": "しゅてんどうじ"}),
            json!({"observed": "きょおはあしだ", "reading": "きょおはあした", "gain": 85.0}),
            json!({"observed": "きょうはあしだ", "reading": "きょうはあした", "gain": 92.0}),
        ];
        struct QueueHost {
            replies: Vec<Value>,
            index: std::cell::Cell<usize>,
        }
        unsafe extern "C" fn mock_complete(
            ctx: *mut c_void,
            _prediction_port: bool,
            _payload: *const c_char,
            _timeout_ms: u64,
        ) -> *mut c_char {
            let host = &*(ctx as *const QueueHost);
            let i = host.index.get();
            host.index.set(i + 1);
            let val = host.replies.get(i).cloned().unwrap_or(Value::Null);
            CString::new(val.to_string()).unwrap().into_raw()
        }
        unsafe extern "C" fn mock_release(_ctx: *mut c_void, ptr: *mut c_char) {
            if !ptr.is_null() {
                drop(CString::from_raw(ptr));
            }
        }
        let host = QueueHost {
            replies,
            index: std::cell::Cell::new(0),
        };
        let call = |payload: Value| -> Value {
            let req = CString::new(payload.to_string()).unwrap();
            let ptr = unsafe {
                zerocon_assist_request(
                    req.as_ptr(),
                    mock_complete,
                    mock_release,
                    (&host as *const QueueHost).cast_mut().cast(),
                )
            };
            unsafe {
                let text = CStr::from_ptr(ptr).to_str().unwrap().to_owned();
                zerocon_engine_free(ptr);
                serde_json::from_str(&text).unwrap()
            }
        };

        // 1. Refinement auto-apply.
        let refined = call(json!({
            "op": "correction",
            "input": "しゅうてんします",
            "baseline": "終点します",
            "originReading": "しゅてんします",
            "originRaw": "shutenshimasu",
            "appliedPrefix": "しゅうてん",
            "inputMode": "qwerty",
        }));
        assert_eq!(refined["text"], "しゅってんします");
        assert_eq!(refined["autoApply"], true);

        // 2. Clean observed auto-revert.
        let reverted = call(json!({
            "op": "correction",
            "input": "しゅうてんどうじ",
            "baseline": "終点童子",
            "originReading": "しゅてんどうじ",
            "originRaw": "shutendouji",
            "appliedPrefix": "しゅうてん",
            "inputMode": "qwerty",
        }));
        assert_eq!(reverted["revertToOrigin"], true);
        assert_eq!(reverted["autoApply"], true);

        // 3. Trailing 2nd typo preserves appliedPrefix.
        let second_typo = call(json!({
            "op": "correction",
            "input": "きょうはあしだ",
            "baseline": "今日はあしだ",
            "originReading": "きょおはあしだ",
            "originRaw": "kyoohaashida",
            "appliedPrefix": "きょうは",
            "inputMode": "qwerty",
        }));
        assert_eq!(second_typo["text"], "きょうはあした");
        assert_eq!(second_typo["autoApply"], true);
        assert_eq!(host.index.get(), 4);
    }

    #[test]
    fn shared_benchmark_and_cpu_tuning_ops_round_trip_via_dispatch() {
        let topo = dispatch(
            &json!({
                "op": "cpuTuningParseTopology",
                "perCoreMaxFreqKHz": [3532800, 3532800, 3532800, 3532800, 3532800, 3532800, 4320000, 4320000],
                "perCoreCapacity": [],
                "availableProcessors": 8
            })
            .to_string(),
        )
        .unwrap();
        assert_eq!(topo["signature"], "sysfs_freq:8:8:1=2+0=6");

        let cands = dispatch(
            &json!({
                "op": "cpuTuningCandidateConfigs",
                "topology": topo,
                "modelSizeBytes": 16_000_000
            })
            .to_string(),
        )
        .unwrap();
        assert!(!cands["configs"].as_array().unwrap().is_empty());

        let workload =
            dispatch(&json!({ "op": "benchmarkQuickWorkload", "totalCases": 840 }).to_string())
                .unwrap();
        assert_eq!(workload["measuredIndices"].as_array().unwrap().len(), 84);
        assert_eq!(workload["warmupIndices"].as_array().unwrap().len(), 9);
        assert_eq!(workload["passes"], 3);

        let policy_raw = unsafe {
            let req = CString::new(
                json!({ "op": "benchmarkQuickWorkload", "totalCases": 840 }).to_string(),
            )
            .unwrap();
            let ptr = zerocon_assist_policy(req.as_ptr());
            let out = CStr::from_ptr(ptr).to_str().unwrap().to_owned();
            zerocon_engine_free(ptr);
            out
        };
        let policy_val: Value = serde_json::from_str(&policy_raw).unwrap();
        assert_eq!(policy_val["measuredIndices"].as_array().unwrap().len(), 84);
    }
}
