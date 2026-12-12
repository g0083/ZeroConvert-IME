package com.zeroconvert.ime.engine

import android.content.Context
import android.os.Build
import android.os.Process
import java.io.File
import java.util.zip.ZipFile

internal object GgmlBackendResolver {
    fun resolveCpuBackendCandidates(context: Context): Array<String> {
        val candidates = linkedSetOf<String>()

        val nativeDir = context.applicationInfo.nativeLibraryDir?.let(::File)
        nativeDir?.listFiles()?.forEach { file ->
            if (file.isFile && isCpuBackendLib(file.name)) {
                candidates += file.name
            }
        }
        if (candidates.isNotEmpty()) {
            return candidates.sorted().toTypedArray()
        }

        val apkPaths = buildList {
            context.applicationInfo.sourceDir?.let(::add)
            context.applicationInfo.splitSourceDirs?.forEach(::add)
        }
        val abis = preferredProcessAbis()
        for (abi in abis) {
            val found = findInApks(apkPaths, "lib/$abi/")
            if (found.isNotEmpty()) {
                return found.sorted().toTypedArray()
            }
        }
        return emptyArray()
    }

    internal fun isCpuBackendLib(name: String): Boolean =
        name == "libggml-cpu.so" || (name.startsWith("libggml-cpu-") && name.endsWith(".so"))

    internal fun filterApkEntryNames(entryNames: Sequence<String>, prefix: String): List<String> =
        entryNames
            .filter { it.startsWith(prefix) }
            .map { it.substring(prefix.length) }
            .filter { '/' !in it && isCpuBackendLib(it) }
            .distinct()
            .sorted()
            .toList()

    private fun findInApks(apkPaths: List<String>, prefix: String): Set<String> {
        val result = linkedSetOf<String>()
        for (apkPath in apkPaths) {
            runCatching {
                ZipFile(apkPath).use { zip ->
                    val names = zip.entries().asSequence().map { it.name }
                    result += filterApkEntryNames(names, prefix)
                }
            }
        }
        return result
    }

    private fun preferredProcessAbis(): List<String> {
        val primary = if (Process.is64Bit()) Build.SUPPORTED_64_BIT_ABIS else Build.SUPPORTED_32_BIT_ABIS
        val combined = linkedSetOf<String>()
        primary.forEach { if (it.isNotBlank()) combined += it }
        Build.SUPPORTED_ABIS.forEach { if (it.isNotBlank()) combined += it }
        if (combined.isEmpty()) combined += "arm64-v8a"
        return combined.toList()
    }
}
