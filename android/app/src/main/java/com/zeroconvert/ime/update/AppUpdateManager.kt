package com.zeroconvert.ime.update

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.provider.Settings
import androidx.core.content.FileProvider
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.io.File
import java.io.FileOutputStream
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest

object AppUpdateManager {
    private const val LATEST_RELEASE_API_URL =
        "https://api.github.com/repos/g0083/ZeroConvert-IME/releases/latest"
    private const val RELEASES_LIST_API_URL =
        "https://api.github.com/repos/g0083/ZeroConvert-IME/releases?per_page=20"
    private const val USER_AGENT = "ZeroConvert-IME-Android-Updater"
    private const val CONNECT_TIMEOUT_MS = 12_000
    private const val READ_TIMEOUT_MS = 25_000
    private const val UPDATES_CACHE_DIR = "updates"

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
                    percent = 0
                )
            )

            val shaText = fetchText(shaAsset.downloadUrl)
            val expectedHash = AppUpdateParser.parseSha256Sum(shaText, apkAsset.name)
                ?: error("SHA256SUMS.txt に ${apkAsset.name} のハッシュが見つかりません")

            val updatesDir = File(context.cacheDir, UPDATES_CACHE_DIR).apply { mkdirs() }
            val safeName = apkAsset.name.replace(Regex("""[^A-Za-z0-9._-]"""), "_")
            val finalFile = File(updatesDir, safeName)
            val partFile = File(updatesDir, "$safeName.part")

            if (partFile.exists()) partFile.delete()
            if (finalFile.exists()) finalFile.delete()

            val actualHash = downloadFileWithSha256(
                url = apkAsset.downloadUrl,
                target = partFile,
                expectedSize = apkAsset.size,
                onProgress = onProgress
            )

            onProgress(
                UpdateDownloadProgress(
                    stage = UpdateDownloadStage.VERIFYING,
                    downloadedBytes = partFile.length(),
                    totalBytes = apkAsset.size ?: partFile.length(),
                    percent = 100
                )
            )

            if (!actualHash.equals(expectedHash, ignoreCase = true)) {
                partFile.delete()
                error("APK の SHA-256 検証に失敗しました")
            }

            if (!partFile.renameTo(finalFile)) {
                partFile.copyTo(finalFile, overwrite = true)
                partFile.delete()
            }

            // Clean up older cached APKs to avoid wasting cache storage.
            updatesDir.listFiles()?.forEach { file ->
                if (file.name != finalFile.name) {
                    file.delete()
                }
            }

            onProgress(
                UpdateDownloadProgress(
                    stage = UpdateDownloadStage.LAUNCHING,
                    downloadedBytes = finalFile.length(),
                    totalBytes = finalFile.length(),
                    percent = 100
                )
            )

            finalFile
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

    private fun downloadFileWithSha256(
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
            var lastEmitMs = 0L
            var lastPercent = -1

            connection.inputStream.use { input ->
                FileOutputStream(target).use { output ->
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
                                    percent = pct
                                )
                            )
                            lastEmitMs = now
                            if (pct != null) lastPercent = pct
                        }
                    }
                    output.fd.sync()
                }
            }

            onProgress(
                UpdateDownloadProgress(
                    stage = UpdateDownloadStage.DOWNLOADING,
                    downloadedBytes = downloaded,
                    totalBytes = contentLength ?: downloaded,
                    percent = 100
                )
            )
            digest.digest().joinToString("") { "%02x".format(it) }
        } finally {
            connection.disconnect()
        }
    }
}
