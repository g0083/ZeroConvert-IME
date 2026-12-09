package com.zeroconvert.ime

import com.zeroconvert.ime.update.AppUpdateParser
import com.zeroconvert.ime.update.GithubReleaseInfo
import com.zeroconvert.ime.update.ReleaseAssetInfo
import com.zeroconvert.ime.update.SemVer
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class AppUpdateModelsTest {

    @Test
    fun semverComparesCoreAndPrereleaseVersions() {
        assertTrue(SemVer.parseOrNull("v0.11.0")!! > SemVer.parseOrNull("0.10.0")!!)
        assertTrue(SemVer.parseOrNull("0.10.1")!! > SemVer.parseOrNull("0.10.1-dev.1")!!)
        assertFalse(SemVer.parseOrNull("v0.10.0")!! > SemVer.parseOrNull("0.10.1-dev.1")!!)
        assertEquals(SemVer.parseOrNull("v0.10.0"), SemVer.parseOrNull("0.10.0"))
        assertNull(SemVer.parseOrNull("site-202612081709-2d1a1f5"))
        assertNull(SemVer.parseOrNull("models-v4.5"))
    }

    @Test
    fun selectsArm64ApkOnArm64DeviceAndUniversalOnX86() {
        val release = GithubReleaseInfo(
            tagName = "v0.10.0",
            name = "ZeroConvert-IME v0.10.0",
            htmlUrl = "https://github.com/g0083/ZeroConvert-IME/releases/tag/v0.10.0",
            body = "notes",
            draft = false,
            prerelease = false,
            assets = listOf(
                ReleaseAssetInfo("ZeroConvert-IME-setup-v0.10.0.exe", "https://example.test/setup.exe", 65_000_000L),
                ReleaseAssetInfo("ZeroConvert-IME-v0.10.0-arm64-debug.apk", "https://example.test/arm64.apk", 53_000_000L),
                ReleaseAssetInfo("ZeroConvert-IME-v0.10.0-universal-debug.apk", "https://example.test/universal.apk", 89_000_000L),
                ReleaseAssetInfo("SHA256SUMS.txt", "https://example.test/SHA256SUMS.txt", 316L)
            )
        )

        val arm64Selection = AppUpdateParser.selectAndroidAssets(release, listOf("arm64-v8a", "armeabi-v7a"))
        assertNotNull(arm64Selection)
        assertEquals("ZeroConvert-IME-v0.10.0-arm64-debug.apk", arm64Selection!!.apkAsset.name)
        assertEquals("SHA256SUMS.txt", arm64Selection.sha256SumsAsset?.name)

        val x86Selection = AppUpdateParser.selectAndroidAssets(release, listOf("x86_64"))
        assertNotNull(x86Selection)
        assertEquals("ZeroConvert-IME-v0.10.0-universal-debug.apk", x86Selection!!.apkAsset.name)
    }

    @Test
    fun picksBestAndroidReleaseSkippingNonAppTagsAndDrafts() {
        val site = GithubReleaseInfo("site-20261208", "Site", "", "", false, false, emptyList())
        val v10 = GithubReleaseInfo(
            "v0.10.0", "v0.10.0", "", "", false, false,
            listOf(ReleaseAssetInfo("ZeroConvert-IME-v0.10.0-arm64-debug.apk", "https://example.test/10.apk", 10L))
        )
        val v11 = GithubReleaseInfo(
            "v0.11.0", "v0.11.0", "", "", false, false,
            listOf(ReleaseAssetInfo("ZeroConvert-IME-v0.11.0-arm64-debug.apk", "https://example.test/11.apk", 11L))
        )
        val draftV12 = GithubReleaseInfo(
            "v0.12.0", "v0.12.0", "", "", true, false,
            listOf(ReleaseAssetInfo("ZeroConvert-IME-v0.12.0-arm64-debug.apk", "https://example.test/12.apk", 12L))
        )

        val picked = AppUpdateParser.pickBestAndroidRelease(
            listOf(site, v10, v11, draftV12),
            listOf("arm64-v8a")
        )
        assertEquals("v0.11.0", picked?.tagName)
    }

    @Test
    fun parsesSha256SumsMatchingAssetName() {
        val text = """
            fb648168d62a05c55ae0e9184947411e150a16f5ffeb6608ba932bd61303f409  ZeroConvert-IME-setup-v0.10.0.exe
            de75a0cf216d57928e38a501b3be894d0b7633a107edeaab97122e40039d4089  ZeroConvert-IME-v0.10.0-arm64-debug.apk
        """.trimIndent()

        assertEquals(
            "de75a0cf216d57928e38a501b3be894d0b7633a107edeaab97122e40039d4089",
            AppUpdateParser.parseSha256Sum(text, "ZeroConvert-IME-v0.10.0-arm64-debug.apk")
        )
        assertNull(AppUpdateParser.parseSha256Sum(text, "missing.apk"))
    }

    @Test
    fun splitByteRangesCoversFileWithoutGaps() {
        assertEquals(
            listOf(0L..2L, 3L..5L, 6L..7L, 8L..9L),
            AppUpdateParser.splitByteRanges(10L, 4)
        )
        assertEquals(
            listOf(0L..0L, 1L..1L),
            AppUpdateParser.splitByteRanges(2L, 4)
        )
        assertTrue(AppUpdateParser.splitByteRanges(0L, 4).isEmpty())
    }
}
