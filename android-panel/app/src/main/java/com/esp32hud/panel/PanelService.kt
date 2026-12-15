package com.esp32hud.panel

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.net.wifi.WifiManager
import android.os.Build
import android.os.IBinder
import android.os.VibrationEffect
import android.os.Vibrator
import android.os.VibratorManager
import android.speech.tts.TextToSpeech
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import java.util.Locale

/**
 * 前景服務：讓 UDP 連線在螢幕關閉、App 切到背景時仍持續，並負責語音／震動／通知提醒。
 */
class PanelService : Service() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
    private lateinit var link: UdpLink
    private var tts: TextToSpeech? = null
    private var ttsReady = false
    private var multicastLock: WifiManager.MulticastLock? = null
    private var linkWasAlive = false

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        PanelRepository.init(this)
        createChannels()
        startInForeground()
        multicastLock = (applicationContext.getSystemService(Context.WIFI_SERVICE) as WifiManager)
            .createMulticastLock("hud-panel").apply {
                setReferenceCounted(false)
                acquire()
            }
        tts = TextToSpeech(this) { status ->
            ttsReady = status == TextToSpeech.SUCCESS
            if (ttsReady) tts?.language = Locale.TRADITIONAL_CHINESE
        }
        link = UdpLink(scope, ::onSignals)
        PanelRepository.sender = link
        link.start()
        PanelRepository.setServiceRunning(true)
        scope.launch { watchLink() }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == ACTION_STOP) {
            stopSelf()
            return START_NOT_STICKY
        }
        return START_STICKY
    }

    override fun onDestroy() {
        PanelRepository.setServiceRunning(false)
        PanelRepository.sender = null
        link.stop()
        scope.cancel()
        tts?.shutdown()
        multicastLock?.release()
        super.onDestroy()
    }

    /** 失聯偵測：戰鬥或釣魚中斷線 → 提醒；恢復也告知 */
    private suspend fun watchLink() {
        while (scope.isActive) {
            val s = PanelRepository.state.value
            val alive = s.linkAlive(System.currentTimeMillis())
            if (linkWasAlive && !alive && (s.live.running || s.fish.armed)) {
                alert("主控台失聯", "戰鬥或釣魚進行中失去連線", strong = true)
            }
            if (alive != linkWasAlive) updateNotification(alive)
            linkWasAlive = alive
            delay(1_000)
        }
    }

    private fun onSignals(signals: List<Signal>) {
        for (sig in signals) {
            when (sig) {
                Signal.Catch -> alert("上鉤了", "自動釣魚已收竿", strong = false)
                Signal.IdentityMismatch -> alert("身分不符", "角色與設定檔不一致，已停止送鍵", strong = true)
                Signal.HeartbeatLost -> alert("插件心跳失聯", "遊戲插件沒有回應", strong = true)
                is Signal.ReportDone -> PanelRepository.addReport(sig.report)
                else -> {}
            }
        }
    }

    private fun alert(title: String, body: String, strong: Boolean) {
        val prefs = PanelRepository.prefs.value
        if (prefs.voice && ttsReady) {
            tts?.speak(title, TextToSpeech.QUEUE_ADD, null, title)
        }
        if (prefs.vibrate) vibrate(strong)
        val nm = getSystemService(NotificationManager::class.java)
        val n = NotificationCompat.Builder(this, CH_ALERT)
            .setSmallIcon(R.drawable.ic_stat_panel)
            .setContentTitle(title)
            .setContentText(body)
            .setPriority(NotificationCompat.PRIORITY_HIGH)
            .setAutoCancel(true)
            .setContentIntent(openAppIntent())
            .build()
        try {
            nm.notify(ALERT_ID + Math.floorMod(title.hashCode(), 16), n)
        } catch (_: SecurityException) {
        }
    }

    private fun vibrate(strong: Boolean) {
        val v: Vibrator = if (Build.VERSION.SDK_INT >= 31) {
            getSystemService(VibratorManager::class.java).defaultVibrator
        } else {
            @Suppress("DEPRECATION")
            getSystemService(Context.VIBRATOR_SERVICE) as Vibrator
        }
        val pattern = if (strong) longArrayOf(0, 300, 150, 300, 150, 300) else longArrayOf(0, 120, 80, 120)
        v.vibrate(VibrationEffect.createWaveform(pattern, -1))
    }

    private fun createChannels() {
        val nm = getSystemService(NotificationManager::class.java)
        nm.createNotificationChannel(
            NotificationChannel(CH_LINK, "副屏連線", NotificationManager.IMPORTANCE_LOW)
                .apply { description = "保持與主控台的 Wi-Fi 連線" }
        )
        nm.createNotificationChannel(
            NotificationChannel(CH_ALERT, "戰鬥提醒", NotificationManager.IMPORTANCE_HIGH)
                .apply { description = "失聯、身分不符、上鉤等提醒" }
        )
    }

    private fun buildOngoing(alive: Boolean): Notification {
        val stop = PendingIntent.getService(
            this, 1, Intent(this, PanelService::class.java).setAction(ACTION_STOP),
            PendingIntent.FLAG_IMMUTABLE,
        )
        return NotificationCompat.Builder(this, CH_LINK)
            .setSmallIcon(R.drawable.ic_stat_panel)
            .setContentTitle(if (alive) "已連線主控台" else "等待主控台")
            .setContentText("Wi-Fi ${UdpLink.localIp()}:${Protocol.PORT}")
            .setOngoing(true)
            .setContentIntent(openAppIntent())
            .addAction(0, "結束連線", stop)
            .build()
    }

    private fun updateNotification(alive: Boolean) {
        try {
            getSystemService(NotificationManager::class.java).notify(ONGOING_ID, buildOngoing(alive))
        } catch (_: SecurityException) {
        }
    }

    private fun startInForeground() {
        val type = if (Build.VERSION.SDK_INT >= 34) ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE else 0
        ServiceCompat.startForeground(this, ONGOING_ID, buildOngoing(false), type)
    }

    private fun openAppIntent(): PendingIntent = PendingIntent.getActivity(
        this, 0, Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
        PendingIntent.FLAG_IMMUTABLE,
    )

    companion object {
        private const val CH_LINK = "link"
        private const val CH_ALERT = "alert"
        private const val ONGOING_ID = 1
        private const val ALERT_ID = 100
        const val ACTION_STOP = "com.esp32hud.panel.STOP"

        fun start(context: Context) {
            context.startForegroundService(Intent(context, PanelService::class.java))
        }

        fun stop(context: Context) {
            context.startService(Intent(context, PanelService::class.java).setAction(ACTION_STOP))
        }
    }
}
