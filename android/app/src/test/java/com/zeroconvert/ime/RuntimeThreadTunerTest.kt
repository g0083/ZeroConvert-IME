package com.zeroconvert.ime

import com.zeroconvert.ime.engine.CpuTopology
import com.zeroconvert.ime.engine.RuntimeThreadTuner
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Test

class RuntimeThreadTunerTest {

    @Test
    fun parsePresentCpuCountHandlesRanges() {
        assertEquals(8, RuntimeThreadTuner.parsePresentCpuCount("0-7", 4))
        assertEquals(8, RuntimeThreadTuner.parsePresentCpuCount("0-3,4-7", 2))
        assertEquals(4, RuntimeThreadTuner.parsePresentCpuCount(null, 4))
    }

    @Test
    fun cpuTopologyRoundTripsJsonWithSharedFields() {
        val raw = JSONObject(
            """
            {
              "logicalCores": 8,
              "physicalCores": 8,
              "performancePhysicalCores": 2,
              "efficiencyClasses": [[1, 2], [0, 6]],
              "clusterMaxFreqKHz": [4320000, 3532800],
              "source": "sysfs_freq",
              "signature": "sysfs_freq:8:8:1=2+0=6"
            }
            """.trimIndent()
        )
        val topology = CpuTopology.fromJson(raw)
        assertEquals(8, topology.logicalCores)
        assertEquals(2, topology.performancePhysicalCores)
        assertEquals(listOf(1 to 2, 0 to 6), topology.efficiencyClasses)
        assertEquals("sysfs_freq:8:8:1=2+0=6", topology.signature)
        val encoded = topology.toJson()
        assertEquals("sysfs_freq", encoded.getString("source"))
        assertEquals(8, encoded.getInt("logicalCores"))
    }

    @Test
    fun parseMeasurementsSkipsInvalidRowsAndPreservesNullableBatch() {
        val parsed = RuntimeThreadTuner.parseMeasurements(
            """
            [
              {"decodeThreads": 2, "directModelFirst": true, "meanNs": 15000000, "completedSamples": 4},
              {"decodeThreads": 4, "batchThreads": 6, "directModelFirst": true, "meanNs": 12000000, "completedSamples": 4},
              {"decodeThreads": 3, "batchThreads": 3, "directModelFirst": true, "meanNs": 0, "completedSamples": 0}
            ]
            """.trimIndent()
        )
        assertEquals(2, parsed.size)
        assertNull(parsed[0].batchThreads)
        assertEquals(6, parsed[1].batchThreads)
    }

    @Test
    fun cacheKeyIncludesSchemaVersionAppVersionEngineRevisionTopologyAndModel() {
        val base = RuntimeThreadTuner.cacheKey(
            engineRevision = "revA",
            topologySignature = "sysfs_freq:8:8:1=2+0=6",
            modelName = "zenz-v3.2-nano-iq4-emb8.gguf",
            modelSizeBytes = 16_350_000L,
            appVersionCode = 100,
        )
        val differentAppVersion = RuntimeThreadTuner.cacheKey(
            engineRevision = "revA",
            topologySignature = "sysfs_freq:8:8:1=2+0=6",
            modelName = "zenz-v3.2-nano-iq4-emb8.gguf",
            modelSizeBytes = 16_350_000L,
            appVersionCode = 101,
        )
        val differentRevision = RuntimeThreadTuner.cacheKey(
            engineRevision = "revB",
            topologySignature = "sysfs_freq:8:8:1=2+0=6",
            modelName = "zenz-v3.2-nano-iq4-emb8.gguf",
            modelSizeBytes = 16_350_000L,
            appVersionCode = 100,
        )
        assertNotEquals(base, differentAppVersion)
        assertNotEquals(base, differentRevision)
        assertEquals(
            "v${RuntimeThreadTuner.TUNING_SCHEMA_VERSION}|100|revA|",
            RuntimeThreadTuner.cachePrefix("revA", 100),
        )
    }
}
