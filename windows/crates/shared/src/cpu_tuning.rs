pub use crate::cpu_tuning_policy::*;
#[cfg(windows)]
use std::path::Path;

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

    let mut worker_cmd = Command::new(worker_exe);
    worker_cmd
        .arg("--conversion-benchmark")
        .current_dir(server_dir)
        .env("PATH", path_env)
        .env("AZOOKEY_LLAMA_BACKEND_DIR", runtime_dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(flags);
    crate::runtime_assets::configure_vulkan_env(&mut worker_cmd, 0);
    let mut child = worker_cmd.spawn().map_err(|e| e.to_string())?;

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
        let mut prior_cmd = Command::new(prior_exe);
        prior_cmd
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
            .creation_flags(creation_flags);
        crate::runtime_assets::configure_vulkan_env(&mut prior_cmd, 0);
        let mut prior_child = match prior_cmd.spawn() {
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


#[cfg(test)]
mod host_tests {
    use super::*;

    #[test]
    fn detect_topology_succeeds_on_host() {
        let topology = detect_topology();
        assert!(topology.logical_cores >= 1);
        assert!(topology.physical_cores >= 1);
        assert!(topology.performance_physical_cores >= 1);
        #[cfg(windows)]
        assert_eq!(topology.source, "win32_processor_info");
    }

}
