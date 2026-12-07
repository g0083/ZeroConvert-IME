use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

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
    let preferred = if perf >= 2 { perf } else { top2_sum.max(perf) };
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
        let perf = efficiency_classes
            .first()
            .map(|&(_, n)| n)
            .unwrap_or(logical_cores);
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
        let perf = efficiency_classes
            .first()
            .map(|&(_, n)| n)
            .unwrap_or(logical_cores);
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
                Some(3_532_800),
                Some(3_532_800),
                Some(3_532_800),
                Some(3_532_800),
                Some(3_532_800),
                Some(3_532_800),
                Some(4_320_000),
                Some(4_320_000),
            ],
            &[],
            8,
        );
        assert_eq!(sysfs_elite.signature(), "sysfs_freq:8:8:1=2+0=6");
        assert_eq!(sysfs_elite.performance_physical_cores, 2);
        let elite_pairs = parallel_candidate_pairs(&sysfs_elite, 3, Some(3), true);
        assert!(elite_pairs
            .iter()
            .any(|p| p.decode_threads == 3 && p.typo_batch_threads == 6));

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
