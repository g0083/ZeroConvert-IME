package com.zeroconvert.ime.engine

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class GgmlBackendResolverTest {
    @Test
    fun matchesOnlyCpuBackendLibraries() {
        assertTrue(GgmlBackendResolver.isCpuBackendLib("libggml-cpu.so"))
        assertTrue(GgmlBackendResolver.isCpuBackendLib("libggml-cpu-android_armv9.2_2.so"))
        assertFalse(GgmlBackendResolver.isCpuBackendLib("libggml.so"))
        assertFalse(GgmlBackendResolver.isCpuBackendLib("libggml-base.so"))
        assertFalse(GgmlBackendResolver.isCpuBackendLib("libzenz_jni.so"))
        assertFalse(GgmlBackendResolver.isCpuBackendLib("libggml-cpu-android_armv9.2_2.so.bak"))
    }

    @Test
    fun filtersApkEntriesByAbiPrefix() {
        val entries = sequenceOf(
            "lib/arm64-v8a/libzenz_jni.so",
            "lib/arm64-v8a/libggml-cpu-android_armv9.2_2.so",
            "lib/arm64-v8a/libggml-cpu-android_armv8.0_1.so",
            "lib/arm64-v8a/nested/libggml-cpu-fake.so",
            "lib/x86_64/libggml-cpu.so",
            "assets/shared-engine/sources.json",
        )
        assertEquals(
            listOf(
                "libggml-cpu-android_armv8.0_1.so",
                "libggml-cpu-android_armv9.2_2.so",
            ),
            GgmlBackendResolver.filterApkEntryNames(entries, "lib/arm64-v8a/"),
        )
        assertEquals(
            listOf("libggml-cpu.so"),
            GgmlBackendResolver.filterApkEntryNames(entries, "lib/x86_64/"),
        )
    }
}
