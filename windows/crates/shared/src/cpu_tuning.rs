use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
#[cfg(windows)]
use std::path::Path;

pub const CURRENT_TUNING_VERSION: u32 = 5;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CpuTopology {
    pub logical_cores: usize,
    pub physical_cores: usize,
    pub performance_physical_cores: usize,
    /// Pairs of `(efficiency_class, physical_core_count)` ordered from highest performance class down.
    pub efficiency_classes: Vec<(u8, usize)>,
    #[serde(default)]
    pub cluster_max_freq_khz: Vec<u32>,
    pub source: String,
}

impl CpuTopology {
    pub fn signature(&self) -> String {
        let classes = if self.efficiency_classes.is_empty() {
            self.physical_cores.to_string()
        } else {
            self.efficiency_classes
                .iter()
                .map(|(class_id, count)| format!("{class_id}={count}"))
                .collect::<Vec<_>>()
                .join("+")
        };
        format!(
            "{}:{}:{}:{}",
            self.source, self.logical_cores, self.physical_cores, classes
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeTuningCandidate {
    pub decode_threads: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub batch_threads: Option<u32>,
    pub direct_model_first: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeTuningMeasurement {
    pub decode_threads: u32,
    #[serde(default)]
    pub batch_threads: Option<u32>,
    pub direct_model_first: bool,
    pub mean_ns: u64,
    pub completed_samples: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ParallelTuningCandidate {
    pub decode_threads: u32,
    pub batch_threads: u32,
    pub typo_decode_threads: u32,
    pub typo_batch_threads: u32,
    pub direct_model_first: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ParallelTuningMeasurement {
    pub decode_threads: u32,
    pub batch_threads: u32,
    pub typo_decode_threads: u32,
    pub typo_batch_threads: u32,
    pub direct_model_first: bool,
    pub parallel_mean_ns: u64,
    pub solo_mean_ns: u64,
    pub completed_samples: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CpuRuntimeTuningConfig {
    #[serde(default)]
    pub tuning_version: u32,
    pub decode_threads: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub batch_threads: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub typo_decode_threads: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub typo_batch_threads: Option<u32>,
    pub direct_model_first: bool,
    pub model_id: String,
    pub topology_signature: String,
}

impl CpuRuntimeTuningConfig {
    pub fn is_valid_for(&self, canonical_model_id: &str, topology_signature: &str) -> bool {
        if self.tuning_version != CURRENT_TUNING_VERSION || self.decode_threads == 0 {
            return false;
        }
        if self.topology_signature != topology_signature || self.model_id.is_empty() {
            return false;
        }
        let stored =
            crate::runtime_assets::canonical_model_id(&self.model_id).unwrap_or(&self.model_id);
        let expected = crate::runtime_assets::canonical_model_id(canonical_model_id)
            .unwrap_or(canonical_model_id);
        stored == expected
    }
}

pub fn derive_typo_threads(
    topology: &CpuTopology,
    conversion_decode_threads: u32,
    conversion_batch_threads: Option<u32>,
) -> (u32, u32) {
    let logical = u32::try_from(topology.logical_cores.max(1)).unwrap_or(u32::MAX);
    if logical <= 3 {
        return (1, 1);
    }
    let half = (logical / 2).max(2);
    let conv_decode = conversion_decode_threads.clamp(1, logical);
    let conv_batch = conversion_batch_threads
        .unwrap_or(conv_decode)
        .clamp(conv_decode, logical);
    let typo_batch = if logical >= 6 {
        logical.saturating_sub(2).max(half).min(8)
    } else {
        half
    };
    let remaining = logical.saturating_sub(conv_decode.min(conv_batch)).max(2);
    let typo_decode = half.min(remaining).max(2);
    (typo_decode, typo_batch)
}

pub fn default_fallback(topology: &CpuTopology, _model_size_bytes: u64) -> CpuRuntimeTuningConfig {
    let logical = u32::try_from(topology.logical_cores.max(1)).unwrap_or(u32::MAX);
    let perf = u32::try_from(topology.performance_physical_cores).unwrap_or(0);
    let top2_sum: u32 = topology
        .efficiency_classes
        .iter()
        .take(2)
        .map(|&(_, count)| u32::try_from(count).unwrap_or(0))
        .sum();
    let preferred = if perf >= 2 {
        perf
    } else {
        top2_sum.max(perf)
    };
    let threads = if logical <= 1 {
        1
    } else {
        preferred.clamp(2, logical.min(4))
    };
    let (typo_decode, typo_batch) = derive_typo_threads(topology, threads, Some(threads));
    CpuRuntimeTuningConfig {
        tuning_version: CURRENT_TUNING_VERSION,
        decode_threads: threads,
        batch_threads: Some(threads),
        typo_decode_threads: Some(typo_decode),
        typo_batch_threads: Some(typo_batch),
        direct_model_first: true,
        model_id: String::new(),
        topology_signature: topology.signature(),
    }
}

pub fn parallel_candidate_pairs(
    topology: &CpuTopology,
    best_conversion_decode: u32,
    best_conversion_batch: Option<u32>,
    direct_model_first: bool,
) -> Vec<ParallelTuningCandidate> {
    let logical = u32::try_from(topology.logical_cores.max(1)).unwrap_or(u32::MAX);
    if logical <= 3 {
        let (td, tb) = derive_typo_threads(topology, best_conversion_decode, best_conversion_batch);
        let conv_d = best_conversion_decode.clamp(1, logical);
        let conv_b = best_conversion_batch
            .unwrap_or(conv_d)
            .clamp(conv_d, logical);
        return vec![ParallelTuningCandidate {
            decode_threads: conv_d,
            batch_threads: conv_b,
            typo_decode_threads: td,
            typo_batch_threads: tb,
            direct_model_first,
        }];
    }
    let half = (logical / 2).max(2);
    let wide_typo_batch = if logical >= 6 {
        logical.saturating_sub(2).max(half).min(8)
    } else {
        half
    };
    let mut conv_options = vec![
        (half / 2).max(2),
        if half >= 3 { half - 1 } else { 2 },
        half,
        best_conversion_decode,
    ];
    for c in &mut conv_options {
        *c = (*c).clamp(1, logical);
    }
    conv_options.sort_unstable();
    conv_options.dedup();
    if conv_options.len() > 4 {
        let best = best_conversion_decode.clamp(1, logical);
        let low = *conv_options.first().unwrap_or(&2);
        let mid = half.clamp(1, logical);
        let high = *conv_options.last().unwrap_or(&half);
        let mut trimmed = vec![low, mid, best, high];
        trimmed.sort_unstable();
        trimmed.dedup();
        conv_options = trimmed;
    }

    let mut typo_batch_options = vec![half, wide_typo_batch];
    typo_batch_options.sort_unstable();
    typo_batch_options.dedup();

    let mut pairs = Vec::new();
    for &conv in &conv_options {
        for &typo_batch in &typo_batch_options {
            if conv.saturating_add(half) > logical {
                continue;
            }
            if conv + 1 < half && typo_batch < wide_typo_batch {
                continue;
            }
            pairs.push(ParallelTuningCandidate {
                decode_threads: conv,
                batch_threads: conv,
                typo_decode_threads: half,
                typo_batch_threads: typo_batch,
                direct_model_first,
            });
        }
    }
    if pairs.is_empty() {
        let (td, tb) = derive_typo_threads(topology, best_conversion_decode, best_conversion_batch);
        let conv_d = best_conversion_decode.clamp(1, logical);
        let conv_b = best_conversion_batch
            .unwrap_or(conv_d)
            .clamp(conv_d, logical);
        pairs.push(ParallelTuningCandidate {
            decode_threads: conv_d,
            batch_threads: conv_b,
            typo_decode_threads: td,
            typo_batch_threads: tb,
            direct_model_first,
        });
    }
    pairs
}

pub fn select_best_parallel(
    measurements: &[ParallelTuningMeasurement],
) -> Option<ParallelTuningMeasurement> {
    let valid: Vec<&ParallelTuningMeasurement> = measurements
        .iter()
        .filter(|m| m.completed_samples > 0 && m.parallel_mean_ns > 0)
        .collect();
    let combined = |m: &ParallelTuningMeasurement| -> u64 {
        if m.solo_mean_ns > 0 {
            m.parallel_mean_ns
                .saturating_mul(65)
                .saturating_add(m.solo_mean_ns.saturating_mul(35))
                / 100
        } else {
            m.parallel_mean_ns
        }
    };
    let min_score = valid.iter().map(|m| combined(m)).min()?;
    let threshold = min_score.saturating_add(min_score / 25);
    valid
        .into_iter()
        .filter(|m| combined(m) <= threshold)
        .min_by_key(|m| {
            (
                m.batch_threads.saturating_add(m.typo_batch_threads),
                combined(m),
                m.parallel_mean_ns,
            )
        })
        .cloned()
}

pub fn build_tuning_config(
    winner: &RuntimeTuningMeasurement,
    model_id: &str,
    topology: &CpuTopology,
) -> CpuRuntimeTuningConfig {
    let (typo_decode, typo_batch) =
        derive_typo_threads(topology, winner.decode_threads, winner.batch_threads);
    CpuRuntimeTuningConfig {
        tuning_version: CURRENT_TUNING_VERSION,
        decode_threads: winner.decode_threads,
        batch_threads: winner.batch_threads,
        typo_decode_threads: Some(typo_decode),
        typo_batch_threads: Some(typo_batch),
        direct_model_first: winner.direct_model_first,
        model_id: crate::runtime_assets::canonical_model_id(model_id)
            .unwrap_or(model_id)
            .to_owned(),
        topology_signature: topology.signature(),
    }
}

pub fn build_parallel_tuning_config(
    winner: &ParallelTuningMeasurement,
    model_id: &str,
    topology: &CpuTopology,
) -> CpuRuntimeTuningConfig {
    CpuRuntimeTuningConfig {
        tuning_version: CURRENT_TUNING_VERSION,
        decode_threads: winner.decode_threads,
        batch_threads: Some(winner.batch_threads),
        typo_decode_threads: Some(winner.typo_decode_threads),
        typo_batch_threads: Some(winner.typo_batch_threads),
        direct_model_first: winner.direct_model_first,
        model_id: crate::runtime_assets::canonical_model_id(model_id)
            .unwrap_or(model_id)
            .to_owned(),
        topology_signature: topology.signature(),
    }
}

/// Cross-process guard preventing background upgrade probing and interactive
/// benchmarks from tuning CPU threads at the same time.
pub struct CpuProbeLock {
    #[cfg(windows)]
    handle: windows::Win32::Foundation::HANDLE,
}

impl CpuProbeLock {
    #[cfg(windows)]
    fn acquire_timeout(timeout_ms: u32) -> Option<Self> {
        use windows::{
            core::w,
            Win32::{
                Foundation::{CloseHandle, WAIT_ABANDONED, WAIT_OBJECT_0},
                System::Threading::{CreateMutexW, WaitForSingleObject},
            },
        };

        let handle =
            unsafe { CreateMutexW(None, false, w!("Local\\ZeroConCpuTuningProbe")) }.ok()?;
        let wait = unsafe { WaitForSingleObject(handle, timeout_ms) };
        if wait == WAIT_OBJECT_0 || wait == WAIT_ABANDONED {
            Some(Self { handle })
        } else {
            let _ = unsafe { CloseHandle(handle) };
            None
        }
    }

    #[cfg(windows)]
    pub fn try_acquire() -> Option<Self> {
        Self::acquire_timeout(0)
    }

    #[cfg(windows)]
    pub fn acquire_with_timeout(timeout_ms: u32) -> Option<Self> {
        Self::acquire_timeout(timeout_ms)
    }

    #[cfg(not(windows))]
    pub fn try_acquire() -> Option<Self> {
        Some(Self {})
    }

    #[cfg(not(windows))]
    pub fn acquire_with_timeout(_timeout_ms: u32) -> Option<Self> {
        Some(Self {})
    }
}

impl Drop for CpuProbeLock {
    fn drop(&mut self) {
        #[cfg(windows)]
        {
            use windows::Win32::{Foundation::CloseHandle, System::Threading::ReleaseMutex};
            let _ = unsafe { ReleaseMutex(self.handle) };
            let _ = unsafe { CloseHandle(self.handle) };
        }
    }
}

#[cfg(windows)]
pub fn probe_cpu_tuning_via_worker(
    worker_exe: &Path,
    runtime_dir: &Path,
    server_dir: &Path,
    model: &Path,
    dictionary: &Path,
    model_id: &str,
    below_normal_priority: bool,
    timeout: std::time::Duration,
) -> Result<Option<CpuRuntimeTuningConfig>, String> {
    use std::io::{BufRead, BufReader, Write};
    use std::os::windows::{io::AsHandle, io::AsRawHandle, process::CommandExt};
    use std::process::{Command, Stdio};
    use std::sync::{atomic::AtomicBool, mpsc, Arc};
    use windows::Win32::{Foundation::HANDLE, System::Threading::TerminateProcess};

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;

    let model_str = model.to_str().ok_or("invalid model path")?;
    let dict_str = dictionary.to_str().ok_or("invalid dictionary path")?;
    let path_env = std::env::join_paths(
        [runtime_dir.to_path_buf(), server_dir.to_path_buf()]
            .into_iter()
            .chain(std::env::split_paths(
                &std::env::var_os("PATH").unwrap_or_default(),
            )),
    )
    .map_err(|e| e.to_string())?;

    let flags = if below_normal_priority {
        CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS
    } else {
        CREATE_NO_WINDOW
    };

    let mut child = Command::new(worker_exe)
        .arg("--conversion-benchmark")
        .current_dir(server_dir)
        .env("PATH", path_env)
        .env("AZOOKEY_LLAMA_BACKEND_DIR", runtime_dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(flags)
        .spawn()
        .map_err(|e| e.to_string())?;

    let process = child
        .as_handle()
        .try_clone_to_owned()
        .map_err(|e| e.to_string())?;
    let (cancel_tx, cancel_rx) = mpsc::channel();
    let timed_out = Arc::new(AtomicBool::new(false));
    let expired = Arc::clone(&timed_out);
    let _watchdog = std::thread::Builder::new()
        .name("cpu-tuning-watchdog".into())
        .spawn(move || {
            if cancel_rx.recv_timeout(timeout) == Err(mpsc::RecvTimeoutError::Timeout) {
                expired.store(true, std::sync::atomic::Ordering::Relaxed);
                let _ = unsafe { TerminateProcess(HANDLE(process.as_raw_handle()), 1) };
            }
        })
        .ok();

    let result = (|| -> Result<Option<CpuRuntimeTuningConfig>, String> {
        let mut stdin = child.stdin.take().ok_or("missing worker stdin")?;
        let mut stdout = BufReader::new(child.stdout.take().ok_or("missing worker stdout")?);
        writeln!(stdin, "{model_str}\n{dict_str}\n0").map_err(|e| e.to_string())?;
        stdin.flush().map_err(|e| e.to_string())?;

        let mut line = String::new();
        let mut ready = false;
        loop {
            line.clear();
            if stdout.read_line(&mut line).map_err(|e| e.to_string())? == 0 {
                break;
            }
            if line.trim_end() == "benchmark:ready" {
                ready = true;
                break;
            }
        }
        if !ready {
            return Err(if timed_out.load(std::sync::atomic::Ordering::Relaxed) {
                "CPU tuning worker timed out during init".into()
            } else {
                "CPU tuning worker exited before ready".into()
            });
        }

        let topology = detect_topology();
        let model_bytes = std::fs::metadata(model).map(|meta| meta.len()).unwrap_or(0);
        let configs = candidate_configs(&topology, model_bytes);
        serde_json::to_writer(
            &mut stdin,
            &serde_json::json!({ "op": "probe_tuning", "configs": configs }),
        )
        .map_err(|e| e.to_string())?;
        writeln!(stdin).map_err(|e| e.to_string())?;
        stdin.flush().map_err(|e| e.to_string())?;

        let mut reply: Option<String> = None;
        loop {
            line.clear();
            if stdout.read_line(&mut line).map_err(|e| e.to_string())? == 0 {
                break;
            }
            if let Some(payload) = line.trim_end().strip_prefix("benchmark:") {
                reply = Some(payload.to_owned());
                break;
            }
        }
        let payload = reply.ok_or_else(|| "missing probe_tuning response".to_string())?;
        let measurements: Option<Vec<RuntimeTuningMeasurement>> =
            serde_json::from_str(&payload).map_err(|e| e.to_string())?;
        let Some(measurements) = measurements else {
            drop(stdin);
            return Ok(None);
        };
        let Some(stage1_winner) = select_best(&measurements) else {
            drop(stdin);
            return Ok(None);
        };

        let reverse_dict = dictionary.join("Reverse").join("reverse-v2.bin");
        let prior_exe = [
            runtime_dir.join("keyboard-prior.exe"),
            server_dir.join("keyboard-prior.exe"),
        ]
        .into_iter()
        .find(|p| p.is_file());

        let parallel_winner = if let Some(prior_exe) = prior_exe.filter(|_| reverse_dict.is_file())
        {
            run_stage2_parallel_probe(
                &mut stdin,
                &mut stdout,
                &prior_exe,
                runtime_dir,
                model,
                &reverse_dict,
                &topology,
                &stage1_winner,
                &measurements,
                flags,
            )
        } else {
            None
        };
        drop(stdin);

        Ok(Some(match parallel_winner {
            Some(best) => build_parallel_tuning_config(&best, model_id, &topology),
            None => build_tuning_config(&stage1_winner, model_id, &topology),
        }))
    })();

    let _ = cancel_tx.send(());
    if result.is_err() {
        let _ = child.kill();
    }
    let _ = child.wait();
    result
}

#[cfg(windows)]
#[allow(clippy::too_many_arguments)]
fn run_stage2_parallel_probe(
    conv_stdin: &mut std::process::ChildStdin,
    conv_stdout: &mut std::io::BufReader<std::process::ChildStdout>,
    prior_exe: &Path,
    runtime_dir: &Path,
    model: &Path,
    reverse_dict: &Path,
    topology: &CpuTopology,
    stage1_winner: &RuntimeTuningMeasurement,
    stage1_measurements: &[RuntimeTuningMeasurement],
    creation_flags: u32,
) -> Option<ParallelTuningMeasurement> {
    use std::io::{BufRead, BufReader, Write};
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    use std::time::Instant;

    let pairs = parallel_candidate_pairs(
        topology,
        stage1_winner.decode_threads,
        stage1_winner.batch_threads,
        stage1_winner.direct_model_first,
    );
    if pairs.len() <= 1 {
        return None;
    }

    let existing_path = std::env::var("PATH").unwrap_or_default();
    let prior_path_env = format!("{};{existing_path}", runtime_dir.display());
    let probe_phrases: [(&str, &str, &str, &str); 2] = [
        (
            "ゴカクニンクダサ",
            "お忙しいところ恐れ入りますが、",
            "ごかくにんくださ",
            "ごかくにんくださ",
        ),
        (
            "ゴツゴンウハイカガデョウカ",
            "打ち合わせの日程について、",
            "gotsugonnuhaikagadeshouka",
            "ごつごんうはいかがでょうか",
        ),
    ];

    let mut results = Vec::with_capacity(pairs.len());
    let mut line = String::new();

    for pair in pairs {
        // Apply conversion thread configuration on the open conversion worker.
        if serde_json::to_writer(
            &mut *conv_stdin,
            &serde_json::json!({
                "op": "configure_tuning",
                "decodeThreads": pair.decode_threads,
                "batchThreads": pair.batch_threads,
                "directModelFirst": pair.direct_model_first,
            }),
        )
        .is_err()
            || writeln!(conv_stdin).is_err()
            || conv_stdin.flush().is_err()
        {
            return None;
        }
        let mut acked = false;
        loop {
            line.clear();
            if conv_stdout.read_line(&mut line).ok().unwrap_or(0) == 0 {
                break;
            }
            if line.trim_end().starts_with("benchmark:") {
                acked = true;
                break;
            }
        }
        if !acked {
            return None;
        }

        // Launch keyboard-prior.exe with this pair's typo thread counts.
        let mut prior_child = match Command::new(prior_exe)
            .arg("--assist")
            .arg(model)
            .arg(reverse_dict)
            .current_dir(runtime_dir)
            .env("PATH", &prior_path_env)
            .env("AZOOKEY_LLAMA_BACKEND_DIR", runtime_dir)
            .env("AZOOKEY_KEYBOARD_PRIOR_GPU_LAYERS", "0")
            .env(
                "AZOOKEY_KEYBOARD_PRIOR_THREADS",
                pair.typo_decode_threads.to_string(),
            )
            .env(
                "AZOOKEY_KEYBOARD_PRIOR_THREADS_BATCH",
                pair.typo_batch_threads.to_string(),
            )
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(creation_flags)
            .spawn()
        {
            Ok(c) => c,
            Err(_) => continue,
        };

        let mut prior_stdin = match prior_child.stdin.take() {
            Some(s) => s,
            None => {
                let _ = prior_child.kill();
                let _ = prior_child.wait();
                continue;
            }
        };
        let mut prior_stdout = match prior_child.stdout.take() {
            Some(s) => BufReader::new(s),
            None => {
                drop(prior_stdin);
                let _ = prior_child.kill();
                let _ = prior_child.wait();
                continue;
            }
        };

        let mut prior_ready = false;
        let mut prior_line = String::new();
        while prior_stdout.read_line(&mut prior_line).ok().unwrap_or(0) > 0 {
            if prior_line.starts_with("ready ") {
                prior_ready = true;
                break;
            }
            prior_line.clear();
        }
        if !prior_ready {
            drop(prior_stdin);
            let _ = prior_child.kill();
            let _ = prior_child.wait();
            continue;
        }

        let mut total_ns: u64 = 0;
        let mut completed: u32 = 0;
        let mut pair_ok = true;
        for &(katakana, ctx, raw, hira) in &probe_phrases {
            let started = Instant::now();
            let conv_req = match serde_json::to_string(&(katakana, ctx)) {
                Ok(s) => s,
                Err(_) => {
                    pair_ok = false;
                    break;
                }
            };
            let (conv_ok, prior_ok) = std::thread::scope(|s| {
                let t_prior = s.spawn(|| -> bool {
                    if writeln!(prior_stdin, "{raw}\t{hira}\t{ctx}").is_err()
                        || prior_stdin.flush().is_err()
                    {
                        return false;
                    }
                    let mut out = String::new();
                    prior_stdout.read_line(&mut out).ok().unwrap_or(0) > 0
                });
                let conv_ok = (|| -> bool {
                    if writeln!(conv_stdin, "{conv_req}").is_err() || conv_stdin.flush().is_err() {
                        return false;
                    }
                    let mut out = String::new();
                    loop {
                        out.clear();
                        if conv_stdout.read_line(&mut out).ok().unwrap_or(0) == 0 {
                            return false;
                        }
                        if out.trim_end().starts_with("benchmark:") {
                            return true;
                        }
                    }
                })();
                let prior_ok = t_prior.join().unwrap_or(false);
                (conv_ok, prior_ok)
            });
            if !conv_ok || !prior_ok {
                pair_ok = false;
                break;
            }
            total_ns = total_ns.saturating_add(started.elapsed().as_nanos() as u64);
            completed += 1;
        }

        drop(prior_stdin);
        let _ = prior_child.wait();

        if pair_ok && completed > 0 {
            let solo_mean_ns = stage1_measurements
                .iter()
                .find(|m| {
                    m.direct_model_first == pair.direct_model_first
                        && m.decode_threads == pair.decode_threads
                        && m.batch_threads.unwrap_or(m.decode_threads) == pair.batch_threads
                })
                .map(|m| m.mean_ns)
                .unwrap_or(stage1_winner.mean_ns);
            results.push(ParallelTuningMeasurement {
                decode_threads: pair.decode_threads,
                batch_threads: pair.batch_threads,
                typo_decode_threads: pair.typo_decode_threads,
                typo_batch_threads: pair.typo_batch_threads,
                direct_model_first: pair.direct_model_first,
                parallel_mean_ns: total_ns / u64::from(completed),
                solo_mean_ns,
                completed_samples: completed,
            });
        }
    }

    select_best_parallel(&results)
}

/// Aggregates `(efficiency_class, logical_threads)` records per physical core.
///
/// Higher Windows `EfficiencyClass` values denote higher-performance cores (e.g., P-cores vs E-cores).
pub fn parse_processor_cores(cores: &[(u8, usize)], logical_fallback: usize) -> CpuTopology {
    let fallback_logical = logical_fallback.max(1);
    if cores.is_empty() {
        return CpuTopology {
            logical_cores: fallback_logical,
            physical_cores: fallback_logical,
            performance_physical_cores: fallback_logical,
            efficiency_classes: vec![(0, fallback_logical)],
            cluster_max_freq_khz: Vec::new(),
            source: "available_parallelism".to_string(),
        };
    }

    let mut by_class: BTreeMap<u8, usize> = BTreeMap::new();
    let mut logical_sum = 0usize;
    for &(eff_class, logical_in_core) in cores {
        *by_class.entry(eff_class).or_default() += 1;
        logical_sum += logical_in_core.max(1);
    }

    let physical_cores = cores.len();
    let efficiency_classes: Vec<(u8, usize)> = by_class.into_iter().rev().collect();
    let performance_physical_cores = efficiency_classes
        .first()
        .map(|&(_, count)| count)
        .unwrap_or(physical_cores);

    CpuTopology {
        logical_cores: logical_sum.max(fallback_logical),
        physical_cores,
        performance_physical_cores,
        efficiency_classes,
        cluster_max_freq_khz: Vec::new(),
        source: "win32_processor_info".to_string(),
    }
}

fn group_descending_within_tolerance(values: &[u32]) -> Vec<Vec<u32>> {
    let mut sorted = values.to_vec();
    sorted.sort_unstable_by(|a, b| b.cmp(a));
    let mut clusters: Vec<Vec<u32>> = Vec::new();
    for value in sorted {
        if let Some(current) = clusters.last_mut() {
            let rep = current[0];
            if rep.abs_diff(value) <= (rep / 100).max(1) {
                current.push(value);
                continue;
            }
        }
        clusters.push(vec![value]);
    }
    clusters
}

pub fn parse_sysfs_topology(
    per_core_max_freq_khz: &[Option<u32>],
    per_core_capacity: &[Option<u32>],
    available_processors: usize,
) -> CpuTopology {
    let freqs: Vec<u32> = per_core_max_freq_khz
        .iter()
        .filter_map(|v| v.filter(|&khz| khz > 0))
        .collect();
    if !freqs.is_empty() {
        let clusters = group_descending_within_tolerance(&freqs);
        let logical_cores = per_core_max_freq_khz.len().max(available_processors).max(1);
        let total_clusters = clusters.len();
        let efficiency_classes: Vec<(u8, usize)> = clusters
            .iter()
            .enumerate()
            .map(|(idx, c)| ((total_clusters - 1 - idx) as u8, c.len()))
            .collect();
        let perf = efficiency_classes.first().map(|&(_, n)| n).unwrap_or(logical_cores);
        return CpuTopology {
            logical_cores,
            physical_cores: logical_cores,
            performance_physical_cores: perf,
            efficiency_classes,
            cluster_max_freq_khz: clusters.iter().map(|c| c[0]).collect(),
            source: "sysfs_freq".to_string(),
        };
    }

    let capacities: Vec<u32> = per_core_capacity
        .iter()
        .filter_map(|v| v.filter(|&cap| cap > 0))
        .collect();
    if !capacities.is_empty() {
        let clusters = group_descending_within_tolerance(&capacities);
        let logical_cores = per_core_capacity.len().max(available_processors).max(1);
        let total_clusters = clusters.len();
        let efficiency_classes: Vec<(u8, usize)> = clusters
            .iter()
            .enumerate()
            .map(|(idx, c)| ((total_clusters - 1 - idx) as u8, c.len()))
            .collect();
        let perf = efficiency_classes.first().map(|&(_, n)| n).unwrap_or(logical_cores);
        return CpuTopology {
            logical_cores,
            physical_cores: logical_cores,
            performance_physical_cores: perf,
            efficiency_classes,
            cluster_max_freq_khz: Vec::new(),
            source: "sysfs_capacity".to_string(),
        };
    }

    let cores = available_processors.max(1);
    CpuTopology {
        logical_cores: cores,
        physical_cores: cores,
        performance_physical_cores: cores,
        efficiency_classes: vec![(0, cores)],
        cluster_max_freq_khz: Vec::new(),
        source: "processor_count".to_string(),
    }
}

pub fn detect_topology() -> CpuTopology {
    let fallback = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
        .max(1);
    #[cfg(windows)]
    {
        if let Some(cores) = query_windows_processor_cores() {
            return parse_processor_cores(&cores, fallback);
        }
    }
    parse_processor_cores(&[], fallback)
}

#[cfg(windows)]
fn query_windows_processor_cores() -> Option<Vec<(u8, usize)>> {
    use windows::Win32::Foundation::ERROR_INSUFFICIENT_BUFFER;
    use windows::Win32::System::SystemInformation::{
        GetLogicalProcessorInformationEx, RelationProcessorCore,
        SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX,
    };

    let mut bytes_required: u32 = 0;
    let first = unsafe {
        GetLogicalProcessorInformationEx(RelationProcessorCore, None, &mut bytes_required)
    };
    if let Err(err) = first {
        if err.code() != ERROR_INSUFFICIENT_BUFFER.to_hresult() || bytes_required == 0 {
            return None;
        }
    } else if bytes_required == 0 {
        return None;
    }

    let mut buffer = vec![0u8; bytes_required as usize];
    let second = unsafe {
        GetLogicalProcessorInformationEx(
            RelationProcessorCore,
            Some(buffer.as_mut_ptr() as *mut SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX),
            &mut bytes_required,
        )
    };
    if second.is_err() {
        return None;
    }

    let used = (bytes_required as usize).min(buffer.len());
    let mut offset = 0usize;
    let mut cores = Vec::new();
    let min_size = std::mem::size_of::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX>();
    while offset + min_size <= used {
        let info = unsafe {
            std::ptr::read_unaligned(
                buffer.as_ptr().add(offset) as *const SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX
            )
        };
        if info.Size == 0 || offset + info.Size as usize > used {
            break;
        }
        if info.Relationship == RelationProcessorCore {
            let proc_rel = unsafe { info.Anonymous.Processor };
            let logical_in_core = (proc_rel.GroupMask[0].Mask.count_ones() as usize).max(1);
            cores.push((proc_rel.EfficiencyClass, logical_in_core));
        }
        offset += info.Size as usize;
    }

    if cores.is_empty() {
        None
    } else {
        Some(cores)
    }
}

pub fn candidate_configs(
    topology: &CpuTopology,
    model_size_bytes: u64,
) -> Vec<RuntimeTuningCandidate> {
    let _ = model_size_bytes;
    let logical = u32::try_from(topology.logical_cores.max(1)).unwrap_or(u32::MAX);
    let perf_cores = u32::try_from(topology.performance_physical_cores.max(1)).unwrap_or(u32::MAX);
    let max_decode = if logical >= 4 {
        logical.saturating_sub(1).min(4)
    } else {
        logical
    };

    let mut distinct_pairs: Vec<(u32, u32)> = Vec::new();
    let mut push_pair = |raw_decode: u32, raw_batch: u32| {
        let decode = raw_decode.clamp(1, logical);
        let batch = raw_batch.clamp(decode, logical);
        if !distinct_pairs.contains(&(decode, batch)) {
            distinct_pairs.push((decode, batch));
        }
    };

    let start_threads = if logical >= 2 { 2 } else { 1 };
    for threads in start_threads..=max_decode {
        push_pair(threads, threads);
    }
    if perf_cores > 4 {
        push_pair(perf_cores.clamp(2, 6), perf_cores.clamp(2, 8));
    }
    if perf_cores >= 4 {
        push_pair(4, perf_cores.clamp(4, 8));
    }
    if logical >= 6 {
        let parallel_budget = logical - 1;
        let min_typo_batch = (logical / 4).max(2);
        let parallel_max_batch = parallel_budget.saturating_sub(min_typo_batch).clamp(4, 12);
        if parallel_max_batch > 4 {
            push_pair(4, parallel_max_batch);
        }
    }
    let default_decode = (logical / 2).clamp(2, 6).min(logical);
    let default_batch = logical
        .saturating_sub(2)
        .max(default_decode)
        .min(12)
        .min(logical);
    push_pair(default_decode, default_batch);

    // Always keep Direct Model-First enabled across all models so hybrid rerank,
    // Viterbi under-conversion rescue, and token-margin auto-commit remain active.
    distinct_pairs
        .into_iter()
        .map(|(decode, batch)| RuntimeTuningCandidate {
            decode_threads: decode,
            batch_threads: Some(batch),
            direct_model_first: true,
        })
        .collect()
}

pub fn select_best(measurements: &[RuntimeTuningMeasurement]) -> Option<RuntimeTuningMeasurement> {
    let valid: Vec<&RuntimeTuningMeasurement> = measurements
        .iter()
        .filter(|m| m.completed_samples > 0 && m.mean_ns > 0)
        .collect();
    let min_mean = valid.iter().map(|m| m.mean_ns).min()?;
    let threshold = min_mean.saturating_add(min_mean.saturating_mul(3) / 100);
    valid
        .into_iter()
        .filter(|m| m.mean_ns <= threshold)
        .min_by_key(|m| {
            (
                m.decode_threads,
                m.mean_ns,
                m.batch_threads.unwrap_or(u32::MAX),
                !m.direct_model_first,
            )
        })
        .cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hybrid(p_cores: usize, p_smt: usize, e_cores: usize) -> Vec<(u8, usize)> {
        let mut cores = Vec::with_capacity(p_cores + e_cores);
        cores.extend(std::iter::repeat_n((1u8, p_smt), p_cores));
        cores.extend(std::iter::repeat_n((0u8, 1usize), e_cores));
        cores
    }

    #[test]
    fn parses_hybrid_and_homogeneous_topologies() {
        let intel_6p_8e = parse_processor_cores(&hybrid(6, 2, 8), 20);
        assert_eq!(intel_6p_8e.logical_cores, 20);
        assert_eq!(intel_6p_8e.physical_cores, 14);
        assert_eq!(intel_6p_8e.performance_physical_cores, 6);
        assert_eq!(intel_6p_8e.efficiency_classes, vec![(1, 6), (0, 8)]);
        assert_eq!(
            intel_6p_8e.signature(),
            "win32_processor_info:20:14:1=6+0=8"
        );

        let intel_8p_16e = parse_processor_cores(&hybrid(8, 2, 16), 32);
        assert_eq!(intel_8p_16e.performance_physical_cores, 8);
        assert_eq!(intel_8p_16e.logical_cores, 32);

        let ryzen_8c = parse_processor_cores(&vec![(0u8, 2); 8], 16);
        assert_eq!(ryzen_8c.logical_cores, 16);
        assert_eq!(ryzen_8c.physical_cores, 8);
        assert_eq!(ryzen_8c.performance_physical_cores, 8);
        assert_eq!(ryzen_8c.efficiency_classes, vec![(0, 8)]);

        let laptop_4c = parse_processor_cores(&vec![(0u8, 2); 4], 8);
        assert_eq!(laptop_4c.logical_cores, 8);
        assert_eq!(laptop_4c.performance_physical_cores, 4);

        let fallback = parse_processor_cores(&[], 6);
        assert_eq!(fallback.source, "available_parallelism");
        assert_eq!(fallback.logical_cores, 6);
        assert_eq!(fallback.performance_physical_cores, 6);
    }

    #[test]
    fn generates_deduplicated_candidates_without_model_hardcoding() {
        let intel_6p_8e = parse_processor_cores(&hybrid(6, 2, 8), 20);
        let small = candidate_configs(&intel_6p_8e, 19_600_000);
        let pairs: Vec<(u32, Option<u32>, bool)> = small
            .iter()
            .map(|c| (c.decode_threads, c.batch_threads, c.direct_model_first))
            .collect();
        assert_eq!(
            pairs,
            vec![
                (2, Some(2), true),
                (3, Some(3), true),
                (4, Some(4), true),
                (6, Some(6), true),
                (4, Some(6), true),
                (4, Some(12), true),
                (6, Some(12), true),
            ]
        );

        let laptop_4c = parse_processor_cores(&vec![(0u8, 2); 4], 8);
        let large = candidate_configs(&laptop_4c, 60_000_000);
        assert_eq!(
            large
                .iter()
                .map(|c| (c.decode_threads, c.batch_threads, c.direct_model_first))
                .collect::<Vec<_>>(),
            vec![
                (2, Some(2), true),
                (3, Some(3), true),
                (4, Some(4), true),
                (4, Some(5), true),
                (4, Some(6), true),
            ]
        );

        let dual = parse_processor_cores(&vec![(0u8, 1); 2], 2);
        let dual_cands = candidate_configs(&dual, 19_600_000);
        assert!(dual_cands.iter().all(|c| c.decode_threads <= 2));
        assert!(dual_cands.iter().all(|c| c.batch_threads.unwrap_or(0) <= 2));
    }

    #[test]
    fn select_best_prefers_fewer_decode_threads_within_three_percent_without_downgrading_batch() {
        let picked_fewer_decode = select_best(&[
            RuntimeTuningMeasurement {
                decode_threads: 2,
                batch_threads: Some(2),
                direct_model_first: true,
                mean_ns: 10_200_000,
                completed_samples: 4,
            },
            RuntimeTuningMeasurement {
                decode_threads: 4,
                batch_threads: Some(6),
                direct_model_first: true,
                mean_ns: 10_000_000,
                completed_samples: 4,
            },
        ])
        .unwrap();
        assert_eq!(picked_fewer_decode.decode_threads, 2);

        let preserved_faster_batch = select_best(&[
            RuntimeTuningMeasurement {
                decode_threads: 4,
                batch_threads: Some(4),
                direct_model_first: false,
                mean_ns: 28_300_000,
                completed_samples: 4,
            },
            RuntimeTuningMeasurement {
                decode_threads: 4,
                batch_threads: Some(6),
                direct_model_first: false,
                mean_ns: 27_450_000,
                completed_samples: 4,
            },
        ])
        .unwrap();
        assert_eq!(preserved_faster_batch.batch_threads, Some(6));

        assert!(select_best(&[RuntimeTuningMeasurement {
            decode_threads: 2,
            batch_threads: Some(2),
            direct_model_first: true,
            mean_ns: 10_000_000,
            completed_samples: 0,
        }])
        .is_none());
    }

    #[test]
    fn detect_topology_succeeds_on_host() {
        let topology = detect_topology();
        assert!(topology.logical_cores >= 1);
        assert!(topology.physical_cores >= 1);
        assert!(topology.performance_physical_cores >= 1);
        #[cfg(windows)]
        assert_eq!(topology.source, "win32_processor_info");
    }

    #[test]
    fn tuning_validity_requires_current_version_topology_and_canonical_model() {
        let legacy: CpuRuntimeTuningConfig = serde_json::from_str(
            r#"{"decode_threads":4,"batch_threads":6,"direct_model_first":true,"model_id":"nano_v4_5_iq4_emb8","topology_signature":"win32_processor_info:20:14:1=6+0=8"}"#,
        )
        .unwrap();
        assert_eq!(legacy.tuning_version, 0);
        assert!(!legacy.is_valid_for("nano_v4_5_iq4_emb8", "win32_processor_info:20:14:1=6+0=8"));

        let current = CpuRuntimeTuningConfig {
            tuning_version: CURRENT_TUNING_VERSION,
            decode_threads: 4,
            batch_threads: Some(6),
            typo_decode_threads: Some(4),
            typo_batch_threads: Some(6),
            direct_model_first: true,
            model_id: "standard_v4_5".into(),
            topology_signature: "win32_processor_info:20:14:1=6+0=8".into(),
        };
        assert!(current.is_valid_for("standard_v4_5_q8", "win32_processor_info:20:14:1=6+0=8"));
        assert!(!current.is_valid_for("nano_v4_5_iq4_emb8", "win32_processor_info:20:14:1=6+0=8"));
        assert!(!current.is_valid_for("standard_v4_5_q8", "win32_processor_info:16:8:0=8"));
    }

    #[test]
    fn parallel_candidate_pairs_and_selection_scale_without_hardcoded_caps() {
        let laptop_4c = parse_processor_cores(&vec![(0u8, 2); 4], 8);
        let pairs_8 = parallel_candidate_pairs(&laptop_4c, 3, Some(3), true);
        assert!(pairs_8
            .iter()
            .all(|p| p.batch_threads + p.typo_decode_threads <= 8));
        assert!(pairs_8
            .iter()
            .any(|p| p.decode_threads == 2 && p.typo_batch_threads == 6));
        assert!(pairs_8
            .iter()
            .any(|p| p.decode_threads == 3 && p.typo_batch_threads == 4));

        let desktop_20 = parse_processor_cores(&hybrid(6, 2, 8), 20);
        let pairs_20 = parallel_candidate_pairs(&desktop_20, 4, Some(6), true);
        assert!(pairs_20
            .iter()
            .all(|p| p.batch_threads + p.typo_decode_threads <= 20));
        assert!(pairs_20.iter().any(|p| p.typo_batch_threads == 8));

        let sysfs_elite = parse_sysfs_topology(
            &[
                Some(3_532_800), Some(3_532_800), Some(3_532_800),
                Some(3_532_800), Some(3_532_800), Some(3_532_800),
                Some(4_320_000), Some(4_320_000),
            ],
            &[],
            8,
        );
        assert_eq!(sysfs_elite.signature(), "sysfs_freq:8:8:1=2+0=6");
        assert_eq!(sysfs_elite.performance_physical_cores, 2);
        let elite_pairs = parallel_candidate_pairs(&sysfs_elite, 3, Some(3), true);
        assert!(elite_pairs.iter().any(|p| p.decode_threads == 3 && p.typo_batch_threads == 6));

        let winner = select_best_parallel(&[
            ParallelTuningMeasurement {
                decode_threads: 2,
                batch_threads: 2,
                typo_decode_threads: 4,
                typo_batch_threads: 4,
                direct_model_first: true,
                parallel_mean_ns: 33_200_000,
                solo_mean_ns: 33_000_000,
                completed_samples: 2,
            },
            ParallelTuningMeasurement {
                decode_threads: 4,
                batch_threads: 4,
                typo_decode_threads: 4,
                typo_batch_threads: 4,
                direct_model_first: true,
                parallel_mean_ns: 40_900_000,
                solo_mean_ns: 26_800_000,
                completed_samples: 2,
            },
        ])
        .unwrap();
        assert_eq!(winner.decode_threads, 2);
        assert_eq!(winner.typo_batch_threads, 4);
    }
}
