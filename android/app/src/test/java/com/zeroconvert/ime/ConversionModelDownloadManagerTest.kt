package com.zeroconvert.ime

import android.content.Context
import android.content.ContextWrapper
import com.zeroconvert.ime.model.ConversionModelDownloadManager
import com.zeroconvert.ime.model.ModelManager
import com.zeroconvert.ime.model.VerifiedModelFile
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.BufferedReader
import java.io.File
import java.io.InputStreamReader
import java.net.InetAddress
import java.net.ServerSocket
import java.nio.file.Files
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.atomic.AtomicInteger
import kotlin.concurrent.thread

class ConversionModelDownloadManagerTest {

    private fun testContext(filesDir: File): Context = object : ContextWrapper(null) {
        override fun getFilesDir(): File = filesDir
    }

    private fun <T> withUnlimitedSpace(block: () -> T): T {
        val prev = ConversionModelDownloadManager.availableBytesProvider
        ConversionModelDownloadManager.availableBytesProvider = { Long.MAX_VALUE }
        return try {
            block()
        } finally {
            ConversionModelDownloadManager.availableBytesProvider = prev
        }
    }

    private fun withTestServer(
        handler: (attempt: Int, headers: Map<String, String>) -> Pair<String, ByteArray>,
        block: (port: Int) -> Unit
    ) {
        val attempts = AtomicInteger(0)
        ServerSocket(0, 8, InetAddress.getByName("127.0.0.1")).use { server ->
            val worker = thread(isDaemon = true) {
                while (!server.isClosed) {
                    val socket = try {
                        server.accept()
                    } catch (_: Exception) {
                        break
                    }
                    socket.use { s ->
                        val reader = BufferedReader(InputStreamReader(s.getInputStream(), Charsets.ISO_8859_1))
                        reader.readLine() // request line
                        val headers = LinkedHashMap<String, String>()
                        while (true) {
                            val line = reader.readLine() ?: break
                            if (line.isEmpty()) break
                            val sep = line.indexOf(':')
                            if (sep > 0) {
                                headers[line.substring(0, sep).trim().lowercase()] = line.substring(sep + 1).trim()
                            }
                        }
                        val (status, body) = handler(attempts.incrementAndGet(), headers)
                        val out = s.getOutputStream()
                        val head = "HTTP/1.1 $status\r\nContent-Length: ${body.size}\r\nConnection: close\r\n\r\n"
                        out.write(head.toByteArray(Charsets.ISO_8859_1))
                        if (body.isNotEmpty()) out.write(body)
                        out.flush()
                    }
                }
            }
            try {
                block(server.localPort)
            } finally {
                server.close()
                worker.join(2000)
            }
        }
    }

    @Test
    fun fullSizeVerifiedPartPromotesWithoutHttpRequest() = withUnlimitedSpace {
        runBlocking {
        val tempDir = Files.createTempDirectory("conv-dl-promote").toFile()
        try {
            val ctx = testContext(tempDir)
            val payload = "verified-model-bytes-v4.5".toByteArray()
            val modelsDir = ModelManager.getModelsDir(ctx)
            val part = File(modelsDir, "test.gguf.part").apply { writeBytes(payload) }
            val sha256 = VerifiedModelFile.sha256(part)

            val spec = ModelManager.BuiltInModelSpec(
                fileName = "test.gguf",
                displayName = "Test Model",
                expectedSize = payload.size.toLong(),
                sha256 = sha256,
                downloadUrl = "http://127.0.0.1:1/unreachable.gguf"
            )

            val result = ConversionModelDownloadManager.download(ctx, spec) {}
            assertTrue("Expected direct promotion without network call, got: $result", result.isSuccess)
            val dest = ConversionModelDownloadManager.modelFile(ctx, spec)
            assertTrue(dest.isFile)
            assertArrayEquals(payload, dest.readBytes())
            assertFalse(part.exists())
        } finally {
            tempDir.deleteRecursively()
        }
        }
    }

    @Test
    fun fullSizeCorruptPartIsDeletedAndRedownloadedFromZero() = withUnlimitedSpace {
        runBlocking {
        val tempDir = Files.createTempDirectory("conv-dl-corrupt").toFile()
        val payload = "fresh-valid-model-payload".toByteArray()
        val expectedFile = File(tempDir, "expected.bin").apply { writeBytes(payload) }
        val expectedSha = VerifiedModelFile.sha256(expectedFile)
        val rangeHeaders = CopyOnWriteArrayList<String?>()
        try {
            withTestServer(
                handler = { _, headers ->
                    rangeHeaders.add(headers["range"])
                    "200 OK" to payload
                }
            ) { port ->
                val ctx = testContext(tempDir)
                val modelsDir = ModelManager.getModelsDir(ctx)
                // Same length as payload, but different content (corrupt .part).
                File(modelsDir, "test.gguf.part").writeBytes(ByteArray(payload.size) { 0x55 })

                val spec = ModelManager.BuiltInModelSpec(
                    fileName = "test.gguf",
                    displayName = "Test Model",
                    expectedSize = payload.size.toLong(),
                    sha256 = expectedSha,
                    downloadUrl = "http://127.0.0.1:$port/model.gguf"
                )

                val result = runBlocking { ConversionModelDownloadManager.download(ctx, spec) {} }
                assertTrue("Expected redownload to succeed, got: $result", result.isSuccess)
                assertEquals(listOf<String?>(null), rangeHeaders)
                assertArrayEquals(payload, ConversionModelDownloadManager.modelFile(ctx, spec).readBytes())
            }
        } finally {
            tempDir.deleteRecursively()
        }
        }
    }

    @Test
    fun http416DeletesStalePartSoNextRetrySucceeds() = withUnlimitedSpace {
        runBlocking {
        val tempDir = Files.createTempDirectory("conv-dl-416").toFile()
        val payload = "valid-payload-after-416".toByteArray()
        val expectedFile = File(tempDir, "expected.bin").apply { writeBytes(payload) }
        val expectedSha = VerifiedModelFile.sha256(expectedFile)
        try {
            withTestServer(
                handler = { attempt, headers ->
                    if (attempt == 1 && headers["range"] != null) {
                        "416 Range Not Satisfiable" to ByteArray(0)
                    } else {
                        "200 OK" to payload
                    }
                }
            ) { port ->
                val ctx = testContext(tempDir)
                val modelsDir = ModelManager.getModelsDir(ctx)
                val part = File(modelsDir, "test.gguf.part").apply { writeBytes("stale".toByteArray()) }

                val spec = ModelManager.BuiltInModelSpec(
                    fileName = "test.gguf",
                    displayName = "Test Model",
                    expectedSize = payload.size.toLong(),
                    sha256 = expectedSha,
                    downloadUrl = "http://127.0.0.1:$port/model.gguf"
                )

                val first = runBlocking { ConversionModelDownloadManager.download(ctx, spec) {} }
                assertTrue(first.isFailure)
                assertFalse("Stale .part must be removed on HTTP 416", part.exists())

                val second = runBlocking { ConversionModelDownloadManager.download(ctx, spec) {} }
                assertTrue("Expected retry after 416 cleanup to succeed, got: $second", second.isSuccess)
                assertArrayEquals(payload, ConversionModelDownloadManager.modelFile(ctx, spec).readBytes())
            }
        } finally {
            tempDir.deleteRecursively()
        }
        }
    }
}
