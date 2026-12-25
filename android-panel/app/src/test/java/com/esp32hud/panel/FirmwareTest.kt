package com.esp32hud.panel

import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

class FirmwareTest {
    private fun image(project: String = "esp32_s31_waker", version: String = "5.1") = ByteArray(1024).also { b ->
        b[0] = 0xE9.toByte()
        intArrayOf(0x32, 0x54, 0xCD, 0xAB).forEachIndexed { i, v -> b[32 + i] = v.toByte() }
        fun put(at: Int, s: String) = s.toByteArray().copyInto(b, 32 + at)
        put(16, version)
        put(48, project)
        put(80, "22:14:05")
        put(96, "Dec 24 2026")
    }

    @Test
    fun readsVersionFromTheFile() {
        val f = FirmwareClient.inspect(image())
        assertEquals("5.1", f.version)
        assertEquals("Dec 24 2026 22:14:05", f.built)
    }

    @Test
    fun rejectsWrongFiles() {
        fun why(b: ByteArray) = assertThrows(FirmwareException::class.java) { FirmwareClient.inspect(b) }.message!!
        assertTrue(why(ByteArray(0)).contains("不是韌體檔"))
        assertTrue(why("PK".toByteArray() + ByteArray(5000)).contains("不是韌體檔"))
        assertTrue(why(image().copyOf(100)).contains("不是韌體檔"))
        assertTrue(why(image(project = "esp32_wow_keyboard")).contains("別塊板子"))
    }

    @Test
    fun parsesBoardReplyAndExplainsErrors() {
        val b = FirmwareClient.parse("""{"status":"ok","version":"5.0","built":"Dec 24 2026 22:14:05","slot":"ota_0","pending":true,"max_bytes":4194304}""")
        assertEquals(BoardFirmware("5.0", "Dec 24 2026 22:14:05", "ota_0", true, 4194304), b)
        assertTrue(FirmwareClient.describe(403, "").contains("配對碼"))
        assertTrue(FirmwareClient.describe(409, """{"msg":"verifying"}""").contains("還在確認"))
        assertTrue(FirmwareClient.describe(400, """{"msg":"wrong_chip"}""").contains("不是 S31"))
        assertTrue(FirmwareClient.describe(400, "壞掉").contains("400"))
    }
}
