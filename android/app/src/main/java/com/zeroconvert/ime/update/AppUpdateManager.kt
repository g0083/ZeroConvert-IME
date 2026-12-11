package com.zeroconvert.ime.update

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.provider.Settings
import androidx.core.content.FileProvider
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.BufferedInputStream
import java.io.BufferedOutputStream
import java.io.File
import java.io.FileInputStream
import java.io.FileOutputStream
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicLong

object AppUpdateManager {
    private const val LATEST_RELEASE_API_URL =
        "https://api.github.com/repos/g0083/ZeroConvert-IME/releases/latest"
    private const val RELEASES_LIST_API_URL =
        "https://api.github.com/repos/g0083/ZeroConvert-IME/releases?per_page=20"
    private const val USER_AGENT = "ZeroConvert-IME-Android-Updater"
    private const val CONNECT_TIMEOUT_MS = 12_000
    private const val READ_TIMEOUT_MS = 30_000
    private const val UPDATES_DIR = "updates"
    private const val PARALLEL_CONNECTIONS = 4
    private const val PARALLEL_MIN_BYTES = 2L * 1024L * 1024L
    private const val IO_BUFFER_BYTES = 256 * 1024

    private val downloadInFlight = AtomicBoolean(false)

    private data class RangeProbe(
        val resolvedUrl: String,
        val totalBytes: Long,
        val supportsRanges: Boolean
    )

    private class RangeUnsupportedException : Exception()

    suspend fun checkForUpdates(
        currentVersion: String,
        supportedAbis: List<String> = Build.SUPPORTED_ABIS.toList()
    ): Result<UpdateCheckResult> = withContext(Dispatchers.IO) {
        runCatching {
            val latestJson = fetchText(LATEST_RELEASE_API_URL)
            val latestRelease = AppUpdateParser.parseReleaseJson(latestJson)
            val chosenRelease = if (
                SemVer.parseOrNull(latestRelease.tagName) != null &&
                AppUpdateParser.selectAndroidAssets(latestRelease, supportedAbis) != null
            ) {
                latestRelease
            } else {
                val listJson = fetchText(RELEASES_LIST_API_URL)
                val releases = AppUpdateParser.parseReleasesListJson(listJson)
                AppUpdateParser.pickBestAndroidRelease(releases, supportedAbis)
                    ?: error("Android APK を含む公開リリースが見つかりませんでした")
            }

            AppUpdateParser.buildUpdateCheckResult(currentVersion, chosenRelease, supportedAbis)
                ?: error("バージョン番号の解析に失敗しました")
        }
    }

    suspend fun downloadAndVerifyApk(
        context: Context,
        update: UpdateCheckResult,
        onProgress: (UpdateDownloadProgress) -> Unit
    ): Result<File> = withContext(Dispatchers.IO) {
        if (!downloadInFlight.compareAndSet(false, true)) {
            return@withContext Result.failure(IllegalStateException("アップデートをすでにダウンロード中です"))
        }
        try {
            runCatching {
                val apkAsset = update.apkAsset
                    ?: error("このリリースにダウンロード可能な APK が見つかりません")
                val shaAsset = update.sha256SumsAsset
                    ?: error("SHA256SUMS.txt がリリースに含まれていません")

                onProgress(
                    UpdateDownloadProgress(
                        stage = UpdateDownloadStage.DOWNLOADING,
                        downloadedBytes = 0L,
                        totalBytes = apkAsset.size,
                        percent = 0,
                        bytesPerSec = null
                    )
                )

                val shaText = fetchText(shaAsset.downloadUrl)
                val expectedHash = AppUpdateParser.parseSha256Sum(shaText, apkAsset.name)
                    ?: error("SHA256SUMS.txt に ${apkAsset.name} のハッシュが見つかりません")

                // Use filesDir instead of cacheDir so Android OS cache cleanup cannot
                // delete an in-progress APK download.
                val updatesDir = File(context.filesDir, UPDATES_DIR).apply { mkdirs() }
                val safeName = apkAsset.name.replace(Regex("""[^A-Za-z0-9._-]"""), "_")
                val nonce = System.currentTimeMillis()
                val finalFile = File(updatesDir, safeName)
                val partFile = File(updatesDir, "$safeName.$nonce.part")

                if (finalFile.exists()) finalFile.delete()

                val actualHash = try {
                    downloadFileWithSha256(
                        url = apkAsset.downloadUrl,
                        target = partFile,
                        expectedSize = apkAsset.size,
                        onProgress = onProgress
                    )
                } catch (e: Throwable) {
                    cleanupTempFiles(partFile)
                    throw e
                }

                onProgress(
                    UpdateDownloadProgress(
                        stage = UpdateDownloadStage.VERIFYING,
                        downloadedBytes = partFile.length(),
                        totalBytes = apkAsset.size ?: partFile.length(),
                        percent = 100,
                        bytesPerSec = null
                    )
                )

                if (!actualHash.equals(expectedHash, ignoreCase = true)) {
                    partFile.delete()
                    error("APK の SHA-256 検証に失敗しました")
                }

                if (!partFile.exists()) {
                    error("ダウンロード済みファイルが見つかりませんでした。もう一度お試しください。")
                }
                if (!updatesDir.exists()) {
                    updatesDir.mkdirs()
                }
                if (!partFile.renameTo(finalFile)) {
                    partFile.copyTo(finalFile, overwrite = true)
                    partFile.delete()
                }

                // Clean up older APKs and any leftover temp files.
                updatesDir.listFiles()?.forEach { file ->
                    if (file.name != finalFile.name) {
                        file.delete()
                    }
                }
                // Also remove legacy cacheDir/updates files if any exist.
                File(context.cacheDir, UPDATES_DIR).takeIf { it.exists() }?.deleteRecursively()

                onProgress(
                    UpdateDownloadProgress(
                        stage = UpdateDownloadStage.LAUNCHING,
                        downloadedBytes = finalFile.length(),
                        totalBytes = finalFile.length(),
                        percent = 100,
                        bytesPerSec = null
                    )
                )

                finalFile
            }
        } finally {
            downloadInFlight.set(false)
        }
    }

    fun canRequestPackageInstalls(context: Context): Boolean {
        return if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            context.packageManager.canRequestPackageInstalls()
        } else {
            true
        }
    }

    fun createUnknownSourcesSettingsIntent(context: Context): Intent {
        return Intent(
            Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
            Uri.parse("package:${context.packageName}")
        ).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
    }

    fun launchApkInstaller(context: Context, apkFile: File): Result<Unit> = runCatching {
        val apkUri = FileProvider.getUriForFile(
            context,
            "${context.packageName}.fileprovider",
            apkFile
        )
        val intent = Intent(Intent.ACTION_VIEW).apply {
            setDataAndType(apkUri, "application/vnd.android.package-archive")
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        }
        context.startActivity(intent)
    }

    private fun fetchText(urlString: String): String {
        val connection = (URL(urlString).openConnection() as HttpURLConnection).apply {
            requestMethod = "GET"
            instanceFollowRedirects = true
            connectTimeout = CONNECT_TIMEOUT_MS
            readTimeout = READ_TIMEOUT_MS
            setRequestProperty("User-Agent", USER_AGENT)
            setRequestProperty("Accept", "application/vnd.github+json")
        }
        return try {
            val code = connection.responseCode
            check(code in 200..299) { "HTTP $code ($urlString)" }
            connection.inputStream.bufferedReader(Charsets.UTF_8).use { it.readText() }
        } finally {
            connection.disconnect()
        }
    }

    private fun cleanupTempFiles(partFile: File) {
        if (partFile.exists()) partFile.delete()
        val parent = partFile.parentFile ?: return
        val prefix = "${partFile.name}."
        parent.listFiles()?.forEach { file ->
            if (file.name.startsWith(prefix)) {
                file.delete()
            }
        }
    }

    private fun calcBytesPerSec(downloaded: Long, startedAtMs: Long): Long? {
        val elapsedMs = System.currentTimeMillis() - startedAtMs
        if (downloaded <= 0L || elapsedMs < 250L) return null
        return (downloaded * 1000L) / elapsedMs
    }

    private fun probeRangeSupport(urlString: String): RangeProbe? {
        return runCatching {
            val connection = (URL(urlString).openConnection() as HttpURLConnection).apply {
                requestMethod = "HEAD"
                instanceFollowRedirects = true
                connectTimeout = CONNECT_TIMEOUT_MS
                readTimeout = CONNECT_TIMEOUT_MS
                setRequestProperty("User-Agent", USER_AGENT)
            }
            try {
                val code = connection.responseCode
                if (code !in 200..299) return@runCatching null
                val acceptRanges = connection.getHeaderField("Accept-Ranges")
                val supportsRanges = acceptRanges?.contains("bytes", ignoreCase = true) == true
                val contentLength = connection.contentLengthLong
                if (contentLength <= 0L) return@runCatching null
                RangeProbe(
                    resolvedUrl = connection.url.toString(),
                    totalBytes = contentLength,
                    supportsRanges = supportsRanges
                )
            } finally {
                connection.disconnect()
            }
        }.getOrNull()
    }

    private suspend fun downloadFileWithSha256(
        url: String,
        target: File,
        expectedSize: Long?,
        onProgress: (UpdateDownloadProgress) -> Unit
    ): String {
        val probe = probeRangeSupport(url)
        if (probe != null && probe.supportsRanges && probe.totalBytes >= PARALLEL_MIN_BYTES) {
            try {
                return downloadParallelWithSha256(probe, target, onProgress)
            } catch (_: RangeUnsupportedException) {
                cleanupTempFiles(target)
            }
        }
        return downloadSingleStreamWithSha256(
            url = probe?.resolvedUrl ?: url,
            target = target,
            expectedSize = probe?.totalBytes ?: expectedSize,
            onProgress = onProgress
        )
    }

    private suspend fun downloadParallelWithSha256(
        probe: RangeProbe,
        target: File,
        onProgress: (UpdateDownloadProgress) -> Unit
    ): String = coroutineScope {
        val ranges = AppUpdateParser.splitByteRanges(probe.totalBytes, PARALLEL_CONNECTIONS)
        if (ranges.size <= 1) throw RangeUnsupportedException()

        val parent = target.parentFile ?: error("ダウンロード先ディレクトリが取得できません")
        parent.mkdirs()
        val partFiles = ranges.indices.map { idx -> File(parent, "${target.name}.$idx") }
        partFiles.forEach { if (it.exists()) it.delete() }

        val downloadedCounter = AtomicLong(0L)
        val cancelled = AtomicBoolean(false)
        val startedAtMs = System.currentTimeMillis()
        val totalBytes = probe.totalBytes

        val progressJob = launch(Dispatchers.IO) {
            while (!cancelled.get()) {
                delay(120L)
                val dl = downloadedCounter.get().coerceAtMost(totalBytes)
                val pct = ((dl * 100L) / totalBytes).coerceIn(0L, 100L).toInt()
                onProgress(
                    UpdateDownloadProgress(
                        stage = UpdateDownloadStage.DOWNLOADING,
                        downloadedBytes = dl,
                        totalBytes = totalBytes,
                        percent = pct,
                        bytesPerSec = calcBytesPerSec(dl, startedAtMs)
                    )
                )
            }
        }

        try {
            val deferreds = ranges.mapIndexed { idx, range ->
                async(Dispatchers.IO) {
                    val chunkFile = partFiles[idx]
                    val connection = (URL(probe.resolvedUrl).openConnection() as HttpURLConnection).apply {
                        requestMethod = "GET"
                        instanceFollowRedirects = true
                        connectTimeout = CONNECT_TIMEOUT_MS
                        readTimeout = READ_TIMEOUT_MS
                        setRequestProperty("User-Agent", USER_AGENT)
                        setRequestProperty("Range", "bytes=${range.first}-${range.last}")
                    }
                    try {
                        val code = connection.responseCode
                        if (code != HttpURLConnection.HTTP_PARTIAL) {
                            cancelled.set(true)
                            throw RangeUnsupportedException()
                        }
                        val expectedLen = range.last - range.first + 1L
                        var written = 0L
                        val buffer = ByteArray(64 * 1024)
                        connection.inputStream.use { input ->
                            BufferedOutputStream(FileOutputStream(chunkFile), IO_BUFFER_BYTES).use { output ->
                                while (true) {
                                    if (cancelled.get()) error("ダウンロードが中断されました")
                                    val read = input.read(buffer)
                                    if (read <= 0) break
                                    output.write(buffer, 0, read)
                                    written += read
                                    downloadedCounter.addAndGet(read.toLong())
                                }
                                output.flush()
                            }
                        }
                        if (written != expectedLen) {
                            cancelled.set(true)
                            error("分割ダウンロードのサイズが一致しません (expected=$expectedLen, actual=$written)")
                        }
                    } finally {
                        connection.disconnect()
                    }
                }
            }
            deferreds.awaitAll()
        } catch (e: Throwable) {
            cancelled.set(true)
            partFiles.forEach { if (it.exists()) it.delete() }
            throw e
        } finally {
            cancelled.set(true)
            progressJob.cancel()
        }

        onProgress(
            UpdateDownloadProgress(
                stage = UpdateDownloadStage.DOWNLOADING,
                downloadedBytes = totalBytes,
                totalBytes = totalBytes,
                percent = 100,
                bytesPerSec = calcBytesPerSec(totalBytes, startedAtMs)
            )
        )

        val digest = MessageDigest.getInstance("SHA-256")
        val copyBuffer = ByteArray(IO_BUFFER_BYTES)
        FileOutputStream(target).use { rawOut ->
            BufferedOutputStream(rawOut, IO_BUFFER_BYTES).use { output ->
                for (chunkFile in partFiles) {
                    BufferedInputStream(FileInputStream(chunkFile), IO_BUFFER_BYTES).use { input ->
                        while (true) {
                            val read = input.read(copyBuffer)
                            if (read <= 0) break
                            output.write(copyBuffer, 0, read)
                            digest.update(copyBuffer, 0, read)
                        }
                    }
                    chunkFile.delete()
                }
                output.flush()
                rawOut.fd.sync()
            }
        }

        digest.digest().joinToString("") { "%02x".format(it) }
    }

    private fun downloadSingleStreamWithSha256(
        url: String,
        target: File,
        expectedSize: Long?,
        onProgress: (UpdateDownloadProgress) -> Unit
    ): String {
        val connection = (URL(url).openConnection() as HttpURLConnection).apply {
            requestMethod = "GET"
            instanceFollowRedirects = true
            connectTimeout = CONNECT_TIMEOUT_MS
            readTimeout = READ_TIMEOUT_MS
            setRequestProperty("User-Agent", USER_AGENT)
        }
        return try {
            val code = connection.responseCode
            check(code in 200..299) { "HTTP $code" }
            val contentLength = connection.contentLengthLong.takeIf { it > 0L } ?: expectedSize
            val digest = MessageDigest.getInstance("SHA-256")
            val buffer = ByteArray(64 * 1024)
            var downloaded = 0L
            val startedAtMs = System.currentTimeMillis()
            var lastEmitMs = 0L
            var lastPercent = -1

            connection.inputStream.use { input ->
                FileOutputStream(target).use { rawOut ->
                    BufferedOutputStream(rawOut, IO_BUFFER_BYTES).use { output ->
                        while (true) {
                            val read = input.read(buffer)
                            if (read <= 0) break
                            output.write(buffer, 0, read)
                            digest.update(buffer, 0, read)
                            downloaded += read
                            val pct = contentLength?.takeIf { it > 0L }?.let { total ->
                                ((downloaded * 100L) / total).coerceIn(0L, 100L).toInt()
                            }
                            val now = System.currentTimeMillis()
                            if (now - lastEmitMs >= 120L || (pct != null && pct != lastPercent)) {
                                onProgress(
                                    UpdateDownloadProgress(
                                        stage = UpdateDownloadStage.DOWNLOADING,
                                        downloadedBytes = downloaded,
                                        totalBytes = contentLength,
                                        percent = pct,
                                        bytesPerSec = calcBytesPerSec(downloaded, startedAtMs)
                                    )
                                )
                                lastEmitMs = now
                                if (pct != null) lastPercent = pct
                            }
                        }
                        output.flush()
                        rawOut.fd.sync()
                    }
                }
            }

            onProgress(
                UpdateDownloadProgress(
                    stage = UpdateDownloadStage.DOWNLOADING,
                    downloadedBytes = downloaded,
                    totalBytes = contentLength ?: downloaded,
                    percent = 100,
                    bytesPerSec = calcBytesPerSec(downloaded, startedAtMs)
                )
            )
            digest.digest().joinToString("") { "%02x".format(it) }
        } finally {
            connection.disconnect()
        }
    }
}
