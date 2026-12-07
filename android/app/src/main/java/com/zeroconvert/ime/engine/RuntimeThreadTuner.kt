package com.zeroconvert.ime.engine

import android.content.Context
import android.util.Log
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.security.MessageDigest

internal data class CpuTopology(
    val logicalCores: Int,
    val physicalCores: Int,
    val performancePhysicalCores: Int,
    val efficiencyClasses: List<Pair<Int, Int>>,
    val clusterMaxFreqKHz: List<Int>,
    val source: String,
    val signature: String,
) {
    fun toJson(): JSONObject = JSONObject()
        .put("logicalCores", logicalCores)
        .put("physicalCores", physicalCores)
        .put("performancePhysicalCores", performancePhysicalCores)
        .put(
            "efficiencyClasses",
            JSONArray().apply {
                for ((cls, count) in efficiencyClasses) {
                    put(JSONArray().put(cls).put(count))
                }
            }
        )
        .put("clusterMaxFreqKHz", JSONArray(clusterMaxFreqKHz))
        .put("source", source)

    companion object {
        fun fromJson(json: JSONObject): CpuTopology {
            val classes = mutableListOf<Pair<Int, Int>>()
            val arr = json.optJSONArray("efficiencyClasses")
            if (arr != null) {
                for (i in 0 until arr.length()) {
                    val pair = arr.optJSONArray(i) ?: continue
                    if (pair.length() >= 2) {
                        classes.add(pair.getInt(0) to pair.getInt(1))
                    }
                }
            }
            val freqs = mutableListOf<Int>()
            val freqArr = json.optJSONArray("clusterMaxFreqKHz")
            if (freqArr != null) {
                for (i in 0 until freqArr.length()) {
                    freqs.add(freqArr.getInt(i))
                }
            }
            return CpuTopology(
                logicalCores = json.optInt("logicalCores", 1).coerceAtLeast(1),
                physicalCores = json.optInt("physicalCores", 1).coerceAtLeast(1),
                performancePhysicalCores = json.optInt("performancePhysicalCores", 1).coerceAtLeast(1),
                efficiencyClasses = classes,
                clusterMaxFreqKHz = freqs,
                source = json.optString("source", "processor_count"),
                signature = json.optString("signature", ""),
            )
        }
    }
}

internal data class TuningCandidate(
    val decodeThreads: Int,
    val batchThreads: Int?,
    val directModelFirst: Boolean,
)

internal data class TuningMeasurement(
    val decodeThreads: Int,
    val batchThreads: Int?,
    val directModelFirst: Boolean,
    val meanNs: Long,
    val completedSamples: Int,
)

internal data class ParallelTuningCandidate(
    val decodeThreads: Int,
    val batchThreads: Int,
    val typoDecodeThreads: Int,
    val typoBatchThreads: Int,
    val directModelFirst: Boolean,
)

internal data class ParallelTuningMeasurement(
    val decodeThreads: Int,
    val batchThreads: Int,
    val typoDecodeThreads: Int,
    val typoBatchThreads: Int,
    val directModelFirst: Boolean,
    val parallelMeanNs: Long,
    val soloMeanNs: Long,
    val completedSamples: Int,
)

internal data class TuningDecision(
    val decodeThreads: Int,
    val batchThreads: Int?,
    val directModelFirst: Boolean,
    val meanNs: Long,
    val measuredConfigs: Int,
    val source: String,
    val typoDecodeThreads: Int = decodeThreads,
    val typoBatchThreads: Int = batchThreads ?: decodeThreads,
)

/**
 * Android sysfs topology reader and SharedPreferences cache for Zenzai thread tuning.
 * Candidate generation, selection, and parallel thread derivation delegate to the
 * shared Rust `cpu_tuning` module via [WindowsEngine.assistPolicy].
 */
internal object RuntimeThreadTuner {
    private const val TAG = "RuntimeThreadTuner"
    private const val PREFS_NAME = "runtime_tuning_prefs"
    internal const val TUNING_SCHEMA_VERSION = 5
    private val probeLock = Any()

    fun readTopology(): CpuTopology {
        val available = Runtime.getRuntime().availableProcessors().coerceAtLeast(1)
        val presentRaw = runCatching { File("/sys/devices/system/cpu/present").readText() }.getOrNull()
        val coreCount = parsePresentCpuCount(presentRaw, available)
        val freqs = JSONArray().apply {
            for (index in 0 until coreCount) {
                val value = runCatching {
                    File("/sys/devices/system/cpu/cpu$index/cpufreq/cpuinfo_max_freq")
                        .readText()
                        .trim()
                        .toIntOrNull()
                }.getOrNull()
                put(value ?: JSONObject.NULL)
            }
        }
        val capacities = JSONArray().apply {
            for (index in 0 until coreCount) {
                val value = runCatching {
                    File("/sys/devices/system/cpu/cpu$index/cpu_capacity")
                        .readText()
                        .trim()
                        .toIntOrNull()
                }.getOrNull()
                put(value ?: JSONObject.NULL)
            }
        }
        val reply = WindowsEngine.assistPolicy(
            JSONObject()
                .put("op", "cpuTuningParseTopology")
                .put("perCoreMaxFreqKHz", freqs)
                .put("perCoreCapacity", capacities)
                .put("availableProcessors", available)
        )
        return CpuTopology.fromJson(reply)
    }

    internal fun parsePresentCpuCount(raw: String?, availableProcessors: Int): Int {
        val fallback = availableProcessors.coerceAtLeast(1)
        if (raw.isNullOrBlank()) return fallback
        var total = 0
        for (part in raw.trim().split(',')) {
            val trimmed = part.trim()
            if (trimmed.isEmpty()) continue
            val dash = trimmed.indexOf('-')
            if (dash < 0) {
                if (trimmed.toIntOrNull() != null) total += 1
            } else {
                val start = trimmed.substring(0, dash).toIntOrNull() ?: continue
                val end = trimmed.substring(dash + 1).toIntOrNull() ?: continue
                if (end >= start) total += (end - start + 1)
            }
        }
        return maxOf(total, fallback)
    }

    fun deriveTypoThreads(
        topology: CpuTopology,
        conversionDecodeThreads: Int,
        conversionBatchThreads: Int?,
    ): Pair<Int, Int> {
        val req = JSONObject()
            .put("op", "cpuTuningDeriveTypoThreads")
            .put("topology", topology.toJson())
            .put("conversionDecodeThreads", conversionDecodeThreads)
        conversionBatchThreads?.let { req.put("conversionBatchThreads", it) }
        val reply = WindowsEngine.assistPolicy(req)
        return reply.getInt("typoDecodeThreads") to reply.getInt("typoBatchThreads")
    }

    fun parallelCandidatePairs(
        topology: CpuTopology,
        bestConversionDecode: Int,
        bestConversionBatch: Int?,
        directModelFirst: Boolean,
    ): List<ParallelTuningCandidate> {
        val req = JSONObject()
            .put("op", "cpuTuningParallelPairs")
            .put("topology", topology.toJson())
            .put("bestConversionDecode", bestConversionDecode)
            .put("directModelFirst", directModelFirst)
        bestConversionBatch?.let { req.put("bestConversionBatch", it) }
        val arr = WindowsEngine.assistPolicy(req).optJSONArray("pairs") ?: return emptyList()
        return buildList(arr.length()) {
            for (i in 0 until arr.length()) {
                val obj = arr.optJSONObject(i) ?: continue
                add(
                    ParallelTuningCandidate(
                        decodeThreads = obj.getInt("decodeThreads"),
                        batchThreads = obj.getInt("batchThreads"),
                        typoDecodeThreads = obj.getInt("typoDecodeThreads"),
                        typoBatchThreads = obj.getInt("typoBatchThreads"),
                        directModelFirst = obj.optBoolean("directModelFirst", true),
                    )
                )
            }
        }
    }

    fun selectBestParallel(measurements: List<ParallelTuningMeasurement>): ParallelTuningMeasurement? {
        if (measurements.isEmpty()) return null
        val arr = JSONArray()
        for (m in measurements) {
            arr.put(
                JSONObject()
                    .put("decodeThreads", m.decodeThreads)
                    .put("batchThreads", m.batchThreads)
                    .put("typoDecodeThreads", m.typoDecodeThreads)
                    .put("typoBatchThreads", m.typoBatchThreads)
                    .put("directModelFirst", m.directModelFirst)
                    .put("parallelMeanNs", m.parallelMeanNs)
                    .put("soloMeanNs", m.soloMeanNs)
                    .put("completedSamples", m.completedSamples)
            )
        }
        val reply = WindowsEngine.assistPolicy(
            JSONObject()
                .put("op", "cpuTuningSelectBestParallel")
                .put("measurements", arr)
        )
        val obj = reply.optJSONObject("winner") ?: return null
        return ParallelTuningMeasurement(
            decodeThreads = obj.getInt("decodeThreads"),
            batchThreads = obj.getInt("batchThreads"),
            typoDecodeThreads = obj.getInt("typoDecodeThreads"),
            typoBatchThreads = obj.getInt("typoBatchThreads"),
            directModelFirst = obj.optBoolean("directModelFirst", true),
            parallelMeanNs = obj.getLong("parallelMeanNs"),
            soloMeanNs = obj.getLong("soloMeanNs"),
            completedSamples = obj.getInt("completedSamples"),
        )
    }

    fun defaultFallback(topology: CpuTopology, modelSizeBytes: Long): TuningDecision {
        val reply = WindowsEngine.assistPolicy(
            JSONObject()
                .put("op", "cpuTuningDefaultFallback")
                .put("topology", topology.toJson())
                .put("modelSizeBytes", modelSizeBytes)
        )
        val batch = if (reply.has("batchThreads") && !reply.isNull("batchThreads")) {
            reply.optInt("batchThreads", -1).takeIf { it > 0 }
        } else {
            null
        }
        val decode = reply.getInt("decodeThreads")
        return TuningDecision(
            decodeThreads = decode,
            batchThreads = batch,
            directModelFirst = reply.optBoolean("directModelFirst", true),
            meanNs = 0L,
            measuredConfigs = 0,
            source = "fallback",
            typoDecodeThreads = reply.optInt("typoDecodeThreads", decode),
            typoBatchThreads = reply.optInt("typoBatchThreads", batch ?: decode),
        )
    }

    fun candidateConfigs(topology: CpuTopology, modelSizeBytes: Long): List<TuningCandidate> {
        val reply = WindowsEngine.assistPolicy(
            JSONObject()
                .put("op", "cpuTuningCandidateConfigs")
                .put("topology", topology.toJson())
                .put("modelSizeBytes", modelSizeBytes)
        )
        val arr = reply.optJSONArray("configs") ?: return emptyList()
        return buildList(arr.length()) {
            for (i in 0 until arr.length()) {
                val obj = arr.optJSONObject(i) ?: continue
                val batch = if (obj.has("batchThreads") && !obj.isNull("batchThreads")) {
                    obj.optInt("batchThreads", -1).takeIf { it > 0 }
                } else {
                    null
                }
                add(
                    TuningCandidate(
                        decodeThreads = obj.getInt("decodeThreads"),
                        batchThreads = batch,
                        directModelFirst = obj.optBoolean("directModelFirst", true),
                    )
                )
            }
        }
    }

    fun selectBest(measurements: List<TuningMeasurement>): TuningMeasurement? {
        if (measurements.isEmpty()) return null
        val arr = JSONArray()
        for (m in measurements) {
            arr.put(
                JSONObject()
                    .put("decodeThreads", m.decodeThreads)
                    .apply { m.batchThreads?.let { put("batchThreads", it) } }
                    .put("directModelFirst", m.directModelFirst)
                    .put("meanNs", m.meanNs)
                    .put("completedSamples", m.completedSamples)
            )
        }
        val reply = WindowsEngine.assistPolicy(
            JSONObject()
                .put("op", "cpuTuningSelectBest")
                .put("measurements", arr)
        )
        val obj = reply.optJSONObject("winner") ?: return null
        val batch = if (obj.has("batchThreads") && !obj.isNull("batchThreads")) {
            obj.optInt("batchThreads", -1).takeIf { it > 0 }
        } else {
            null
        }
        return TuningMeasurement(
            decodeThreads = obj.getInt("decodeThreads"),
            batchThreads = batch,
            directModelFirst = obj.optBoolean("directModelFirst", true),
            meanNs = obj.getLong("meanNs"),
            completedSamples = obj.getInt("completedSamples"),
        )
    }

    fun configsToJsonArray(configs: List<TuningCandidate>): JSONArray {
        val array = JSONArray()
        for (config in configs) {
            array.put(
                JSONObject()
                    .put("decodeThreads", config.decodeThreads)
                    .apply { config.batchThreads?.let { put("batchThreads", it) } }
                    .put("directModelFirst", config.directModelFirst)
            )
        }
        return array
    }

    fun parseMeasurements(rawJson: String): List<TuningMeasurement> {
        if (rawJson.isBlank() || rawJson == "null") return emptyList()
        val array = runCatching { JSONArray(rawJson) }.getOrNull() ?: return emptyList()
        return parseMeasurements(array)
    }

    fun parseMeasurements(array: JSONArray): List<TuningMeasurement> {
        return buildList(array.length()) {
            for (index in 0 until array.length()) {
                val entry = array.optJSONObject(index) ?: continue
                val decodeThreads = entry.optInt("decodeThreads", -1)
                if (decodeThreads <= 0) continue
                val batchThreads = if (entry.has("batchThreads") && !entry.isNull("batchThreads")) {
                    entry.optInt("batchThreads", -1).takeIf { it > 0 }
                } else {
                    null
                }
                val meanNs = entry.optLong("meanNs", -1L)
                val completedSamples = entry.optInt("completedSamples", 0)
                if (meanNs <= 0L || completedSamples <= 0) continue
                add(
                    TuningMeasurement(
                        decodeThreads = decodeThreads,
                        batchThreads = batchThreads,
                        directModelFirst = entry.optBoolean("directModelFirst", false),
                        meanNs = meanNs,
                        completedSamples = completedSamples,
                    )
                )
            }
        }
    }

    fun cachePrefix(
        engineRevision: String,
        appVersionCode: Int = com.zeroconvert.ime.BuildConfig.VERSION_CODE,
    ): String = "v$TUNING_SCHEMA_VERSION|$appVersionCode|$engineRevision|"

    fun cacheKey(
        engineRevision: String,
        topologySignature: String,
        modelName: String,
        modelSizeBytes: Long,
        appVersionCode: Int = com.zeroconvert.ime.BuildConfig.VERSION_CODE,
    ): String = "${cachePrefix(engineRevision, appVersionCode)}$topologySignature|$modelName:$modelSizeBytes"

    private fun pruneStaleEntries(prefs: android.content.SharedPreferences, currentPrefix: String) {
        val staleKeys = prefs.all.keys.filter { !it.startsWith(currentPrefix) }
        if (staleKeys.isEmpty()) return
        val editor = prefs.edit()
        for (staleKey in staleKeys) {
            editor.remove(staleKey)
        }
        editor.apply()
    }

    fun engineRevision(context: Context): String {
        return runCatching {
            val fingerprint = context.applicationContext.assets
                .open("shared-engine/sources.json")
                .bufferedReader()
                .use { it.readText() }
            MessageDigest.getInstance("SHA-256")
                .digest(fingerprint.toByteArray())
                .joinToString("") { "%02x".format(it) }
        }.getOrDefault("unknown")
    }

    fun loadCached(
        context: Context,
        engineRevision: String,
        topology: CpuTopology,
        model: File,
    ): TuningDecision? {
        val prefs = context.applicationContext.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
        val prefix = cachePrefix(engineRevision)
        val key = cacheKey(engineRevision, topology.signature, model.name, model.length())
        val raw = prefs.getString(key, null)
        if (raw == null) {
            pruneStaleEntries(prefs, prefix)
            return null
        }
        val json = runCatching { JSONObject(raw) }.getOrNull() ?: return null
        val decodeThreads = json.optInt("decodeThreads", -1)
        if (decodeThreads <= 0) return null
        val batchThreads = if (json.has("batchThreads") && !json.isNull("batchThreads")) {
            json.optInt("batchThreads", -1).takeIf { it > 0 }
        } else {
            null
        }
        val storedTypoDecode = json.optInt("typoDecodeThreads", -1).takeIf { it > 0 }
        val storedTypoBatch = json.optInt("typoBatchThreads", -1).takeIf { it > 0 }
        val (typoDecodeThreads, typoBatchThreads) = if (storedTypoDecode != null && storedTypoBatch != null) {
            storedTypoDecode to storedTypoBatch
        } else {
            deriveTypoThreads(topology, decodeThreads, batchThreads)
        }
        return TuningDecision(
            decodeThreads = decodeThreads,
            batchThreads = batchThreads,
            directModelFirst = json.optBoolean("directModelFirst", false),
            meanNs = json.optLong("meanNs", 0L),
            measuredConfigs = json.optInt("measuredConfigs", 0),
            source = "cached",
            typoDecodeThreads = typoDecodeThreads,
            typoBatchThreads = typoBatchThreads,
        )
    }

    fun saveCached(
        context: Context,
        engineRevision: String,
        topology: CpuTopology,
        model: File,
        decision: TuningDecision,
        measurements: List<TuningMeasurement> = emptyList(),
    ) {
        val prefs = context.applicationContext.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
        val prefix = cachePrefix(engineRevision)
        val key = cacheKey(engineRevision, topology.signature, model.name, model.length())
        val payload = JSONObject()
            .put("schemaVersion", TUNING_SCHEMA_VERSION)
            .put("appVersionCode", com.zeroconvert.ime.BuildConfig.VERSION_CODE)
            .put("decodeThreads", decision.decodeThreads)
            .apply { decision.batchThreads?.let { put("batchThreads", it) } }
            .put("typoDecodeThreads", decision.typoDecodeThreads)
            .put("typoBatchThreads", decision.typoBatchThreads)
            .put("directModelFirst", decision.directModelFirst)
            .put("meanNs", decision.meanNs)
            .put("measuredConfigs", decision.measuredConfigs)
            .put("source", decision.source)
            .put("topology", topology.signature)
            .put("clusterFreqsKHz", JSONArray(topology.clusterMaxFreqKHz))
            .put("engineRevision", engineRevision)
            .put("modelName", model.name)
            .put("modelSize", model.length())
            .put("updatedAtMs", System.currentTimeMillis())
        if (measurements.isNotEmpty()) {
            val encoded = JSONArray()
            for (item in measurements) {
                encoded.put(
                    JSONObject()
                        .put("decodeThreads", item.decodeThreads)
                        .apply { item.batchThreads?.let { put("batchThreads", it) } }
                        .put("directModelFirst", item.directModelFirst)
                        .put("meanNs", item.meanNs)
                        .put("completedSamples", item.completedSamples)
                )
            }
            payload.put("measurements", encoded)
        }
        val editor = prefs.edit().putString(key, payload.toString())
        for (existingKey in prefs.all.keys) {
            if (existingKey != key && !existingKey.startsWith(prefix)) {
                editor.remove(existingKey)
            }
        }
        editor.commit()
    }

    fun resolveOrProbeForBenchmark(
        context: Context,
        model: File,
        runProbe: ((String) -> String)? = null,
    ): TuningDecision = synchronized(probeLock) {
        val topology = readTopology()
        val revision = engineRevision(context)
        loadCached(context, revision, topology, model)?.let { cached ->
            Log.i(
                TAG,
                "Benchmark cached tuning for ${model.name}: decode=${cached.decodeThreads} " +
                    "batch=${cached.batchThreads} typoDecode=${cached.typoDecodeThreads} " +
                    "typoBatch=${cached.typoBatchThreads} directModelFirst=${cached.directModelFirst} " +
                    "topology=${topology.signature}"
            )
            return cached
        }
        if (runProbe == null) {
            return defaultFallback(topology, model.length())
        }
        val candidates = candidateConfigs(topology, model.length())
        val raw = runProbe(configsToJsonArray(candidates).toString())
        val measurements = parseMeasurements(raw)
        val best = selectBest(measurements)
            ?: return defaultFallback(topology, model.length())
        val (typoDecode, typoBatch) = deriveTypoThreads(topology, best.decodeThreads, best.batchThreads)
        val decision = TuningDecision(
            decodeThreads = best.decodeThreads,
            batchThreads = best.batchThreads,
            directModelFirst = best.directModelFirst,
            meanNs = best.meanNs,
            measuredConfigs = measurements.size,
            source = "probed",
            typoDecodeThreads = typoDecode,
            typoBatchThreads = typoBatch,
        )
        saveCached(context, revision, topology, model, decision, measurements)
        Log.i(
            TAG,
            "Benchmark auto-tuned ${model.name}: decode=${decision.decodeThreads} " +
                "batch=${decision.batchThreads} typoDecode=${decision.typoDecodeThreads} " +
                "typoBatch=${decision.typoBatchThreads} directModelFirst=${decision.directModelFirst} " +
                "meanMs=${"%.2f".format(decision.meanNs / 1_000_000.0)} " +
                "topology=${topology.signature} freqsKHz=${topology.clusterMaxFreqKHz}"
        )
        decision
    }
}
