package com.esp32hud.panel

import java.io.DataInputStream
import java.io.IOException
import java.net.InetSocketAddress
import java.net.Socket
import java.nio.ByteBuffer
import java.nio.ByteOrder

/** 手機畫面 → S31 的連線（TCP 8895），格式寫在韌體的 main/pc_screen.h */
class CastLink private constructor(private val s: Socket) : AutoCloseable {
    private val input = DataInputStream(s.getInputStream())
    private var seq = 0

    /** 板子在遊戲模式：會故意放慢，把時間留給按鍵 */
    var game = false
        private set

    /** 送一格並等板子收下；null＝畫面沒變，只保持連線 */
    fun send(jpeg: ByteArray?) {
        seq++
        s.getOutputStream().run {
            write(head(jpeg?.size ?: 0, seq))
            if (jpeg != null) write(jpeg)
            flush()
        }
        while (jpeg != null || input.available() >= 8) {
            val (magic, v) = read(input)
            if (magic == "S31I") game = v and 1 != 0
            else if (magic == "S31A") { if (v == seq) return } else throw IOException("回覆格式不對")
        }
    }

    override fun close() = s.close()

    companion object {
        const val PORT = 8895

        fun head(len: Int, seq: Int): ByteArray =
            ByteBuffer.allocate(16).order(ByteOrder.LITTLE_ENDIAN).put("S31F".toByteArray()).putInt(len).putInt(seq).putInt(0).array()

        fun hello(code: String): ByteArray = "S31P".toByteArray() + code.toByteArray().copyOf(8)

        private fun read(i: DataInputStream): Pair<String, Int> {
            val b = ByteArray(8)
            i.readFully(b)
            return String(b, 0, 4) to ByteBuffer.wrap(b).order(ByteOrder.LITTLE_ENDIAN).getInt(4)
        }

        /** 配對碼不對或板子不肯收時丟 GuideException，連不上丟 IOException */
        fun open(host: String, code: String): CastLink {
            val s = Socket()
            try {
                s.tcpNoDelay = true
                s.connect(InetSocketAddress(host, PORT), 4_000)
                s.soTimeout = 9_000          // 板子可能要先等電腦副屏讓出來
                s.getOutputStream().write(hello(code))
                val (magic, v) = read(DataInputStream(s.getInputStream()))
                if (magic != "S31O") throw IOException("回覆格式不對")
                if (v == 1) throw GuideException("配對碼不對，請看板子畫面上的 6 位數字", badCode = true)
                if (v != 0) throw IOException("板子忙碌中")
                s.soTimeout = 5_000
                return CastLink(s)
            } catch (e: Exception) {
                s.close()
                throw e
            }
        }
    }
}
