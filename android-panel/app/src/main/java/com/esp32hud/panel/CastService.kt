package com.esp32hud.panel

import android.app.Activity
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.ColorMatrix
import android.graphics.ColorMatrixColorFilter
import android.graphics.Paint
import android.graphics.PixelFormat
import android.hardware.display.DisplayManager
import android.hardware.display.VirtualDisplay
import android.media.Image
import android.media.ImageReader
import android.media.projection.MediaProjection
import android.media.projection.MediaProjectionManager
import android.os.Build
import android.os.Handler
import android.os.HandlerThread
import android.os.IBinder
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.util.concurrent.Semaphore
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread

/** on＝服務在跑；message 可以直接給人看 */
data class CastUi(val on: Boolean = false, val message: String = "", val error: Boolean = false)

/** 把手機畫面傳到 S31。每次都要使用者在系統視窗同意 */
class CastService : Service() {
    @Volatile private var running = false
    private var projection: MediaProjection? = null
    private var display: VirtualDisplay? = null
    private var reader: ImageReader? = null
    private var handler: HandlerThread? = null
    private var sender: Thread? = null
    @Volatile private var link: CastLink? = null
    private val fresh = Semaphore(0)

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val grant = intent?.let { grantOf(it) }
        if (intent?.action == ACTION_STOP || grant == null) {
            stopSelf()
            return START_NOT_STICKY
        }
        if (running) return START_NOT_STICKY
        PanelRepository.init(this)
        try {
            foreground()
            begin(grant)
        } catch (_: RuntimeException) {
            // 同意已過期、系統不准在背景開始等
            _ui.value = CastUi(message = "手機不允許擷取畫面，請再按一次並選同意", error = true)
            stopSelf()
        }
        return START_NOT_STICKY
    }

    private fun begin(grant: Intent) {
        val h = HandlerThread("cast").apply { start() }.also { handler = it }
        val p = getSystemService(MediaProjectionManager::class.java).getMediaProjection(Activity.RESULT_OK, grant)
            ?: throw IllegalStateException()
        projection = p
        p.registerCallback(object : MediaProjection.Callback() {
            override fun onStop() = stopSelf()
        }, Handler(h.looper))
        // 虛擬螢幕直接開成 S31 的大小，系統會等比例縮好、置中，轉向時也會自己調整
        val r = ImageReader.newInstance(GuideLayout.W, GuideLayout.H, PixelFormat.RGBA_8888, 3).also { reader = it }
        r.setOnImageAvailableListener({ fresh.release() }, Handler(h.looper))
        display = p.createVirtualDisplay(
            "S31", GuideLayout.W, GuideLayout.H, resources.displayMetrics.densityDpi,
            DisplayManager.VIRTUAL_DISPLAY_FLAG_AUTO_MIRROR, r.surface, null, null,
        )
        running = true
        _ui.value = CastUi(on = true, message = "正在連線…")
        sender = thread(name = "cast-send") { sendLoop(r) }
    }

    private fun sendLoop(r: ImageReader) {
        val enc = Encoder()
        var last: ByteArray? = null
        try {
            while (running) {
                val prefs = PanelRepository.prefs.value
                try {
                    CastLink.open(prefs.wakerHost, prefs.guideCode).use { l ->
                        link = l
                        last?.let(l::send)       // 畫面沒在動時，重連後也要先有一格
                        while (running) {
                            report(l.game)
                            val t = System.nanoTime()
                            val got = fresh.tryAcquire(1, TimeUnit.SECONDS)
                            fresh.drainPermits()
                            val jpeg = if (got) r.acquireLatestImage()?.use(enc::encode) else null
                            l.send(jpeg)
                            if (jpeg != null) last = jpeg
                            val rest = MIN_FRAME_MS - (System.nanoTime() - t) / 1_000_000
                            if (rest > 0) Thread.sleep(rest)
                        }
                    }
                } catch (_: IOException) {
                    if (running) {
                        _ui.value = CastUi(on = true, message = "連不到 S31（${prefs.wakerHost}），會一直重試", error = true)
                        Thread.sleep(2_000)
                    }
                }
            }
        } catch (e: GuideException) {
            _ui.value = CastUi(message = e.message.orEmpty(), error = true)
            stopSelf()
        } catch (_: InterruptedException) {
        } catch (e: IllegalStateException) {
            if (running) stopSelf()              // 擷取已被系統關閉
        } finally {
            link = null
            r.close()
            enc.close()
        }
    }

    private fun report(game: Boolean) {
        val m = if (game) "正在傳到 S31；遊戲模式中會放慢，把時間留給按鍵" else "正在傳到 S31"
        if (_ui.value.message != m) _ui.value = CastUi(on = true, message = m)
    }

    override fun onDestroy() {
        running = false
        display?.release()
        projection?.stop()
        runCatching { link?.close() }
        sender?.interrupt() ?: reader?.close()
        handler?.quitSafely()
        _ui.value.let { if (it.on) _ui.value = CastUi(message = "已停止傳送") }
        super.onDestroy()
    }

    private fun foreground() {
        val nm = getSystemService(NotificationManager::class.java)
        nm.createNotificationChannel(NotificationChannel(CHANNEL, "手機畫面傳到 S31", NotificationManager.IMPORTANCE_LOW))
        val flags = PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
        val n = NotificationCompat.Builder(this, CHANNEL)
            .setSmallIcon(R.drawable.ic_stat_panel)
            .setContentTitle("手機畫面正在傳到 S31")
            .setContentText("手機上看得到的都會顯示在 S31，包括通知")
            .setOngoing(true)
            .setContentIntent(PendingIntent.getActivity(this, 0, Intent(this, MainActivity::class.java), flags))
            .addAction(0, "停止傳送", PendingIntent.getService(this, 1, Intent(this, CastService::class.java).setAction(ACTION_STOP), flags))
            .build()
        val type = if (Build.VERSION.SDK_INT >= 29) ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION else 0
        ServiceCompat.startForeground(this, NOTE_ID, n, type)
    }

    /** 重複使用同一組緩衝，免得每格都配置好幾 MB */
    private class Encoder {
        private var raw: Bitmap? = null
        private val out = Bitmap.createBitmap(GuideLayout.W, GuideLayout.JPEG_H, Bitmap.Config.ARGB_8888)
        private val canvas = Canvas(out)
        private val buf = ByteArrayOutputStream(256 * 1024)
        private val paint = Paint().apply {
            val k = 219f / 255f                  // S31 的解碼器固定以 16~235 還原
            colorFilter = ColorMatrixColorFilter(ColorMatrix(floatArrayOf(k, 0f, 0f, 0f, 16f, 0f, k, 0f, 0f, 16f, 0f, 0f, k, 0f, 16f, 0f, 0f, 0f, 1f, 0f)))
        }

        fun encode(i: Image): ByteArray {
            val p = i.planes[0]
            val w = p.rowStride / p.pixelStride
            val b = raw?.takeIf { it.width == w } ?: Bitmap.createBitmap(w, i.height, Bitmap.Config.ARGB_8888).also { raw = it }
            b.copyPixelsFromBuffer(p.buffer)
            out.eraseColor(0xFF101010.toInt())
            canvas.drawBitmap(b, 0f, 0f, paint)
            buf.reset()
            out.compress(Bitmap.CompressFormat.JPEG, 80, buf)
            return buf.toByteArray()
        }

        fun close() {
            raw?.recycle()
            out.recycle()
        }
    }

    companion object {
        private const val CHANNEL = "cast"
        private const val NOTE_ID = 42
        private const val MIN_FRAME_MS = 50L
        private const val ACTION_STOP = "com.esp32hud.panel.CAST_STOP"
        private const val EXTRA_GRANT = "grant"
        private val _ui = MutableStateFlow(CastUi())
        val ui = _ui.asStateFlow()

        fun start(c: Context, grant: Intent) =
            ContextCompat.startForegroundService(c, Intent(c, CastService::class.java).putExtra(EXTRA_GRANT, grant))

        fun stop(c: Context) {
            c.stopService(Intent(c, CastService::class.java))
        }

        @Suppress("DEPRECATION")
        private fun grantOf(i: Intent): Intent? =
            if (Build.VERSION.SDK_INT >= 34) i.getParcelableExtra(EXTRA_GRANT, Intent::class.java) else i.getParcelableExtra(EXTRA_GRANT)
    }
}
