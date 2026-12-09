package com.zeroconvert.ime.update

import org.json.JSONArray
import org.json.JSONObject

data class SemVer(
    val major: Int,
    val minor: Int,
    val patch: Int,
    val prerelease: List<String> = emptyList()
) : Comparable<SemVer> {

    override fun compareTo(other: SemVer): Int {
        if (major != other.major) return major.compareTo(other.major)
        if (minor != other.minor) return minor.compareTo(other.minor)
        if (patch != other.patch) return patch.compareTo(other.patch)
        if (prerelease.isEmpty() && other.prerelease.isEmpty()) return 0
        if (prerelease.isEmpty()) return 1
        if (other.prerelease.isEmpty()) return -1

        val count = maxOf(prerelease.size, other.prerelease.size)
        for (i in 0 until count) {
            val a = prerelease.getOrNull(i) ?: return -1
            val b = other.prerelease.getOrNull(i) ?: return 1
            if (a == b) continue
            val aNum = a.toLongOrNull()
            val bNum = b.toLongOrNull()
            return when {
                aNum != null && bNum != null -> aNum.compareTo(bNum)
                aNum != null -> -1
                bNum != null -> 1
                else -> a.compareTo(b)
            }
        }
        return 0
    }

    override fun toString(): String {
        val core = "$major.$minor.$patch"
        return if (prerelease.isEmpty()) core else "$core-${prerelease.joinToString(".")}"
    }

    companion object {
        private val VERSION_REGEX =
            Regex("""^v?(\d+)\.(\d+)\.(\d+)(?:-([0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*))?(?:\+[0-9A-Za-z.-]+)?$""")

        fun parseOrNull(raw: String): SemVer? {
            val trimmed = raw.trim()
            val match = VERSION_REGEX.matchEntire(trimmed) ?: return null
            val major = match.groupValues[1].toIntOrNull() ?: return null
            val minor = match.groupValues[2].toIntOrNull() ?: return null
            val patch = match.groupValues[3].toIntOrNull() ?: return null
            val preRaw = match.groupValues[4]
            val prerelease = if (preRaw.isEmpty()) emptyList() else preRaw.split('.')
            return SemVer(major, minor, patch, prerelease)
        }
    }
}

data class ReleaseAssetInfo(
    val name: String,
    val downloadUrl: String,
    val size: Long?
)

data class GithubReleaseInfo(
    val tagName: String,
    val name: String,
    val htmlUrl: String,
    val body: String,
    val draft: Boolean,
    val prerelease: Boolean,
    val assets: List<ReleaseAssetInfo>
)

data class SelectedAndroidAssets(
    val apkAsset: ReleaseAssetInfo,
    val sha256SumsAsset: ReleaseAssetInfo?
)

data class UpdateCheckResult(
    val currentVersion: String,
    val latestVersion: String,
    val latestTag: String,
    val releaseName: String,
    val releaseUrl: String,
    val releaseNotes: String,
    val updateAvailable: Boolean,
    val apkAsset: ReleaseAssetInfo?,
    val sha256SumsAsset: ReleaseAssetInfo?
)

enum class UpdateDownloadStage {
    DOWNLOADING,
    VERIFYING,
    LAUNCHING
}

data class UpdateDownloadProgress(
    val stage: UpdateDownloadStage,
    val downloadedBytes: Long,
    val totalBytes: Long?,
    val percent: Int?,
    val bytesPerSec: Long? = null
)

object AppUpdateParser {
    const val SHA256SUMS_ASSET_NAME = "SHA256SUMS.txt"

    fun splitByteRanges(totalBytes: Long, parts: Int): List<LongRange> {
        if (totalBytes <= 0L || parts <= 0) return emptyList()
        val count = minOf(parts.toLong(), totalBytes)
        val base = totalBytes / count
        val remainder = totalBytes % count
        val result = ArrayList<LongRange>(count.toInt())
        var start = 0L
        for (i in 0 until count) {
            val len = base + if (i < remainder) 1L else 0L
            val end = start + len - 1L
            result.add(start..end)
            start = end + 1L
        }
        return result
    }

    fun parseReleaseJson(jsonText: String): GithubReleaseInfo {
        return parseReleaseObject(JSONObject(jsonText))
    }

    fun parseReleasesListJson(jsonText: String): List<GithubReleaseInfo> {
        val array = JSONArray(jsonText)
        return buildList(array.length()) {
            for (i in 0 until array.length()) {
                val obj = array.optJSONObject(i) ?: continue
                add(parseReleaseObject(obj))
            }
        }
    }

    private fun parseReleaseObject(obj: JSONObject): GithubReleaseInfo {
        val assetsArray = obj.optJSONArray("assets")
        val assets = buildList {
            if (assetsArray != null) {
                for (i in 0 until assetsArray.length()) {
                    val item = assetsArray.optJSONObject(i) ?: continue
                    val name = item.optString("name", "").trim()
                    val url = item.optString("browser_download_url", "").trim()
                    val size = if (item.has("size") && !item.isNull("size")) item.optLong("size", -1L).takeIf { it >= 0 } else null
                    if (name.isNotEmpty() && url.isNotEmpty()) {
                        add(ReleaseAssetInfo(name = name, downloadUrl = url, size = size))
                    }
                }
            }
        }
        return GithubReleaseInfo(
            tagName = obj.optString("tag_name", "").trim(),
            name = obj.optString("name", "").trim(),
            htmlUrl = obj.optString("html_url", "").trim(),
            body = obj.optString("body", ""),
            draft = obj.optBoolean("draft", false),
            prerelease = obj.optBoolean("prerelease", false),
            assets = assets
        )
    }

    fun selectAndroidAssets(
        release: GithubReleaseInfo,
        supportedAbis: List<String>
    ): SelectedAndroidAssets? {
        val apkAssets = release.assets.filter { it.name.endsWith(".apk", ignoreCase = true) }
        if (apkAssets.isEmpty()) return null

        val prefersArm64 = supportedAbis.any { it.equals("arm64-v8a", ignoreCase = true) }
        val apk = if (prefersArm64) {
            apkAssets.firstOrNull { isPreferredApk(it.name, "arm64", preferRelease = true) }
                ?: apkAssets.firstOrNull { isPreferredApk(it.name, "arm64", preferRelease = false) }
                ?: apkAssets.firstOrNull { isPreferredApk(it.name, "universal", preferRelease = true) }
                ?: apkAssets.firstOrNull { isPreferredApk(it.name, "universal", preferRelease = false) }
                ?: apkAssets.first()
        } else {
            apkAssets.firstOrNull { isPreferredApk(it.name, "universal", preferRelease = true) }
                ?: apkAssets.firstOrNull { isPreferredApk(it.name, "universal", preferRelease = false) }
                ?: apkAssets.firstOrNull { !it.name.contains("arm64", ignoreCase = true) }
                ?: apkAssets.first()
        }

        val sha256 = release.assets.firstOrNull {
            it.name.equals(SHA256SUMS_ASSET_NAME, ignoreCase = true)
        }
        return SelectedAndroidAssets(apkAsset = apk, sha256SumsAsset = sha256)
    }

    private fun isPreferredApk(name: String, archToken: String, preferRelease: Boolean): Boolean {
        val lower = name.lowercase()
        if (!lower.contains(archToken)) return false
        return if (preferRelease) !lower.contains("debug") else true
    }

    fun pickBestAndroidRelease(
        releases: List<GithubReleaseInfo>,
        supportedAbis: List<String>
    ): GithubReleaseInfo? {
        var bestVersion: SemVer? = null
        var bestRelease: GithubReleaseInfo? = null
        for (release in releases) {
            if (release.draft || release.prerelease) continue
            val version = SemVer.parseOrNull(release.tagName) ?: continue
            if (selectAndroidAssets(release, supportedAbis) == null) continue
            if (bestVersion == null || version > bestVersion) {
                bestVersion = version
                bestRelease = release
            }
        }
        return bestRelease
    }

    fun buildUpdateCheckResult(
        currentVersionRaw: String,
        release: GithubReleaseInfo,
        supportedAbis: List<String>
    ): UpdateCheckResult? {
        val current = SemVer.parseOrNull(currentVersionRaw) ?: return null
        val latest = SemVer.parseOrNull(release.tagName) ?: return null
        val selected = selectAndroidAssets(release, supportedAbis)
        return UpdateCheckResult(
            currentVersion = current.toString(),
            latestVersion = latest.toString(),
            latestTag = release.tagName,
            releaseName = release.name,
            releaseUrl = release.htmlUrl,
            releaseNotes = release.body,
            updateAvailable = latest > current,
            apkAsset = selected?.apkAsset,
            sha256SumsAsset = selected?.sha256SumsAsset
        )
    }

    fun parseSha256Sum(contents: String, filename: String): String? {
        for (line in contents.lineSequence()) {
            val trimmed = line.trim()
            if (trimmed.isEmpty()) continue
            val parts = trimmed.split(Regex("""\s+"""), limit = 2)
            if (parts.size < 2) continue
            val hash = parts[0]
            val name = parts[1].trimStart('*').trim()
            if (name.equals(filename, ignoreCase = true)) {
                if (hash.length == 64 && hash.all { it in '0'..'9' || it in 'a'..'f' || it in 'A'..'F' }) {
                    return hash.lowercase()
                }
                return null
            }
        }
        return null
    }
}
