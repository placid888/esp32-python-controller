package com.esp32hud.panel

import android.graphics.Bitmap
import android.media.Image
import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaFormat
import android.os.Build
import android.os.Handler
import android.os.HandlerThread
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit

/**
 * H.264 硬體解碼成 Bitmap（主控台 `gview:4` 影片串流用）。
 *
 * 不輸出到 Surface：解出的 YUV 直接轉成 Bitmap，畫面頁的縮放、點選、取色都沿用原本的圖片流程。
 * 解碼器回呼在自己的執行緒上；[feed] 由收封包的執行緒呼叫，最多等 30 ms 拿輸入緩衝。
 */
class VideoDecoder(val width: Int, val height: Int, private val onFrame: (Bitmap) -> Unit, private val onError: (String) -> Unit) {
    private val thread = HandlerThread("video-decode").apply { start() }
    private val inputs = LinkedBlockingQueue<Int>()
    private val codec: MediaCodec = MediaCodec.createDecoderByType(MediaFormat.MIMETYPE_VIDEO_AVC)
    @Volatile private var closed = false
    private var pixels = IntArray(0)

    init {
        codec.setCallback(object : MediaCodec.Callback() {
            override fun onInputBufferAvailable(c: MediaCodec, index: Int) {
                inputs.offer(index)
            }

            override fun onOutputBufferAvailable(c: MediaCodec, index: Int, info: MediaCodec.BufferInfo) {
                if (closed) return
                try {
                    val img = c.getOutputImage(index)
                    if (img != null) {
                        toBitmap(img)?.let(onFrame)
                        img.close()
                    }
                    c.releaseOutputBuffer(index, false)
                } catch (e: Exception) {
                    if (!closed) onError(e.message ?: "解碼輸出失敗")
                }
            }

            override fun onError(c: MediaCodec, e: MediaCodec.CodecException) {
                if (!closed) onError(e.diagnosticInfo ?: "解碼器錯誤")
            }

            override fun onOutputFormatChanged(c: MediaCodec, format: MediaFormat) {}
        }, Handler(thread.looper))
        val fmt = MediaFormat.createVideoFormat(MediaFormat.MIMETYPE_VIDEO_AVC, width, height).apply {
            setInteger(MediaFormat.KEY_COLOR_FORMAT, MediaCodecInfo.CodecCapabilities.COLOR_FormatYUV420Flexible)
            if (Build.VERSION.SDK_INT >= 30) setInteger(MediaFormat.KEY_LOW_LATENCY, 1)
        }
        codec.configure(fmt, null, null, 0)
        codec.start()
    }

    /** 送一格 Annex-B 位元流；拿不到輸入緩衝（解碼器忙）就丟掉這格並回傳 false */
    fun feed(data: ByteArray, off: Int, len: Int, ptsUs: Long): Boolean {
        if (closed) return false
        val idx = inputs.poll(30, TimeUnit.MILLISECONDS) ?: return false
        return try {
            val buf = codec.getInputBuffer(idx) ?: return false
            buf.clear()
            if (len > buf.capacity()) {
                codec.queueInputBuffer(idx, 0, 0, ptsUs, 0)
                return false
            }
            buf.put(data, off, len)
            codec.queueInputBuffer(idx, 0, len, ptsUs, 0)
            true
        } catch (e: Exception) {
            if (!closed) onError(e.message ?: "解碼輸入失敗")
            false
        }
    }

    fun close() {
        closed = true
        try {
            codec.stop()
        } catch (_: Exception) {
        }
        codec.release()
        thread.quitSafely()
    }

    /** YUV 4:2:0（任何排列）→ ARGB Bitmap，只取主控台送來的可見範圍 */
    private fun toBitmap(img: Image): Bitmap? {
        val crop = img.cropRect
        val w = minOf(width, crop.width())
        val h = minOf(height, crop.height())
        if (w <= 0 || h <= 0 || img.planes.size < 3) return null
        if (pixels.size != w * h) pixels = IntArray(w * h)
        yuvToArgb(img, crop.left, crop.top, w, h, pixels)
        return Bitmap.createBitmap(pixels, w, h, Bitmap.Config.ARGB_8888)
    }

    private var yArr = ByteArray(0)
    private var uArr = ByteArray(0)
    private var vArr = ByteArray(0)

    /** 平面整塊複製成陣列再逐點換算，比每點呼叫 ByteBuffer.get 快很多 */
    private fun yuvToArgb(img: Image, x0: Int, y0: Int, w: Int, h: Int, out: IntArray) {
        val yp = img.planes[0]
        val up = img.planes[1]
        val vp = img.planes[2]
        yArr = copyPlane(yp.buffer, yArr)
        uArr = copyPlane(up.buffer, uArr)
        vArr = copyPlane(vp.buffer, vArr)
        val ya = yArr
        val ua = uArr
        val va = vArr
        val yRow = yp.rowStride
        val yPix = yp.pixelStride
        val uRow = up.rowStride
        val uPix = up.pixelStride
        val vRow = vp.rowStride
        val vPix = vp.pixelStride
        var o = 0
        for (y in 0 until h) {
            val sy = y + y0
            val yOff = sy * yRow
            val cy = sy shr 1
            val uOff = cy * uRow
            val vOff = cy * vRow
            for (x in 0 until w) {
                val sx = x + x0
                val cx = sx shr 1
                val yy = ya[yOff + sx * yPix].toInt() and 0xFF
                val u = (ua[uOff + cx * uPix].toInt() and 0xFF) - 128
                val v = (va[vOff + cx * vPix].toInt() and 0xFF) - 128
                out[o++] = yuvPixel(yy, u, v)
            }
        }
    }

    private fun copyPlane(b: java.nio.ByteBuffer, reuse: ByteArray): ByteArray {
        val n = b.remaining()
        val arr = if (reuse.size >= n) reuse else ByteArray(n)
        b.get(arr, 0, n)
        return arr
    }

    companion object {
        /** BT.601 有限範圍 YUV → ARGB（OpenH264 預設） */
        fun yuvPixel(y: Int, u: Int, v: Int): Int {
            val c = (y - 16).coerceAtLeast(0) * 1193
            val r = ((c + 1634 * v) shr 10).coerceIn(0, 255)
            val g = ((c - 833 * v - 400 * u) shr 10).coerceIn(0, 255)
            val b = ((c + 2066 * u) shr 10).coerceIn(0, 255)
            return (0xFF shl 24) or (r shl 16) or (g shl 8) or b
        }
    }
}
