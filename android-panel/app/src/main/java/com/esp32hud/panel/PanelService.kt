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
import android.speech.tts.TextToSpeech
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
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

    /** 等待物品名稱的上鉤通知 */
    @Volatile
    private var catchJob: Job? = null

    @Volatile
    private var lootAtMs = 0L
    private lateinit var link: UdpLink
    private var tts: TextToSpeech? = null
    private var ttsReady = false
    private var multicastLock: WifiManager.MulticastLock? = null
    private var linkWasAlive = false
    /** 通知上的急停結果短句；幾秒後清掉 */
    @Volatile private var stopNote: String? = null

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
        scope.launch { watchSounds() }
        scope.launch { watchGameAudio() }
        scope.launch { watchStop() }
        scope.launch { watchBook() }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == ACTION_STOP) {
            stopSelf()
            return START_NOT_STICKY
        }
        if (intent?.action == ACTION_ESTOP) {
            // 通知上的「緊急停止」：鎖定畫面也能按
            if (!EstopShortcut.fire(this)) {
                stopNote = "急停未送出：還沒有主控台"
                updateNotification(linkWasAlive)
            }
        }
        return START_STICKY
    }

    override fun onDestroy() {
        PanelRepository.setServiceRunning(false)
        PanelRepository.quietRemote("gstream", "0")
        PanelRepository.sender = null
        GameAudioPlayer.stop()
        link.stop()
        scope.cancel()
        tts?.shutdown()
        multicastLock?.release()
        super.onDestroy()
    }

    /** 狀態變化 → 音效 */
    private suspend fun watchSounds() {
        var prev = PanelRepository.state.value
        PanelRepository.state.collect { now ->
            SfxDiff.events(prev, now).forEach(SoundBoard::play)
            prev = now
        }
    }

    /** 收聽遊戲聲音：開著就每 4 秒向主控台續約，關掉時通知主控台停止 */
    private suspend fun watchGameAudio() {
        var wasOn = false
        while (scope.isActive) {
            val p = PanelRepository.prefs.value
            GameAudioPlayer.setVolume(p.gameAudioVolume)
            GameAudioPlayer.setBoost(p.gameAudioBoost)
            if (p.gameAudio) {
                GameAudioPlayer.start()
                PanelRepository.quietRemote("gstream", p.gameAudioQuality.toString())
            } else if (wasOn) {
                GameAudioPlayer.stop()
                PanelRepository.quietRemote("gstream", "0")
            }
            wasOn = p.gameAudio
            // 切換開關或品質時要立刻生效：最多等 4 秒，設定變了就提早醒來
            var waited = 0
            while (waited < 4_000 && PanelRepository.prefs.value.let {
                    it.gameAudio == p.gameAudio && it.gameAudioQuality == p.gameAudioQuality && it.gameAudioVolume == p.gameAudioVolume && it.gameAudioBoost == p.gameAudioBoost
                }) {
                delay(200)
                waited += 200
            }
        }
    }

    /** 遊戲警示：主控台每筆送兩次，依 id 去重 */
    private val seenAlerts = ArrayDeque<Long>()

    private fun onGameAlert(a: Signal.GameAlert) {
        if (a.id in seenAlerts) return
        seenAlerts.addLast(a.id)
        while (seenAlerts.size > 64) seenAlerts.removeFirst()
        PanelRepository.addGameAlert(GameAlertItem(System.currentTimeMillis(), a.kind, a.label, a.text))
        val prefs = PanelRepository.prefs.value
        val e = SfxEvent.forGameKind(a.kind)
        if (!prefs.gameAlerts || (e != null && !prefs.sfxEnabled(e))) return
        e?.let(SoundBoard::play)
        val urgent = a.kind in SfxEvent.URGENT_GAME
        if (prefs.gameAlertSpeak && prefs.voice && ttsReady) {
            // 先讓音效響，再唸內容
            val say = if (a.text.isBlank()) a.label else "${a.label}，${a.text}"
            tts?.playSilentUtterance(450, TextToSpeech.QUEUE_ADD, null)
            tts?.speak(say.take(80), TextToSpeech.QUEUE_ADD, null, "ga${a.id}")
        }
        if (urgent) {
            if (prefs.vibrate) vibrate(true)
            notify(a.label, a.text.ifBlank { "遊戲裡需要你處理" })
        } else if (prefs.vibrate) {
            vibrate(false)
        }
    }

    /** 離開模式或定時停止觸發：一定要讓人知道（不受遊戲警示開關影響） */
    private fun onAwayStopped(reason: String) {
        SoundBoard.play(SfxEvent.ESTOP)
        val prefs = PanelRepository.prefs.value
        if (prefs.vibrate) vibrate(true)
        if (prefs.voice && ttsReady) tts?.speak("已自動停止，$reason".take(80), TextToSpeech.QUEUE_ADD, null, "away")
        notify("已自動停止全部操作", reason)
        PanelRepository.showRemoteMsg("已自動停止：$reason")
    }

    /** 失聯偵測：戰鬥或釣魚中斷線 → 提醒；恢復也告知 */
    private suspend fun watchLink() {
        var lostDuringWork = false
        while (scope.isActive) {
            val s = PanelRepository.state.value
            val alive = s.linkAlive(System.currentTimeMillis())
            if (linkWasAlive && !alive && (s.live.running || s.fish.armed)) {
                SoundBoard.play(SfxEvent.LINK_LOST)
                lostDuringWork = true
                alert("主控台失聯", "戰鬥或釣魚進行中失去連線", strong = true)
            }
            if (!linkWasAlive && alive && lostDuringWork) {
                SoundBoard.play(SfxEvent.LINK_BACK)
                lostDuringWork = false
            }
            if (alive != linkWasAlive) updateNotification(alive)
            linkWasAlive = alive
            delay(1_000)
        }
    }

    /** 連上主控台就把練專業的資料存進手機，電腦關了也能查；任務攻略要使用者按過才存 */
    private suspend fun watchBook() {
        while (scope.isActive) {
            val now = System.currentTimeMillis()
            if (PanelRepository.state.value.linkAlive(now)) {
                TradeBook.ask(now)?.let { PanelRepository.quietRemote("book", it) }
                QuestBook.ask(now)?.let { PanelRepository.quietRemote("book", it) }
            }
            // 任務攻略有好幾千段，這一批到了就接著要下一批
            delay(if (QuestBook.busy) 15 else 300)
        }
    }

    private fun onSignals(signals: List<Signal>) {
        for (sig in signals) {
            when (sig) {
                Signal.Catch -> {
                    SoundBoard.play(SfxEvent.CATCH)
                    onCatch()
                }
                is Signal.Loot -> {
                    catchJob?.cancel()
                    lootAtMs = System.currentTimeMillis()
                    alert("釣到 ${sig.item}", "自動釣魚已收竿", strong = false)
                }
                Signal.IdentityMismatch -> {
                    SoundBoard.play(SfxEvent.IDENTITY)
                    alert("身分不符", "角色與設定檔不一致，已停止送鍵", strong = true)
                }
                Signal.HeartbeatLost -> {
                    SoundBoard.play(SfxEvent.HEARTBEAT)
                    alert("插件心跳失聯", "遊戲插件沒有回應", strong = true)
                }
                is Signal.ReportDone -> {
                    val best = sig.report.full && SfxDiff.isNewBest(PanelRepository.history.value, sig.report)
                    SoundBoard.play(if (best) SfxEvent.NEW_BEST else SfxEvent.REPORT)
                    PanelRepository.addReport(sig.report)
                }
                is Signal.ControlReply -> SoundBoard.play(SfxEvent.REMOTE_OK)
                is Signal.RemoteMsg -> {
                    SoundBoard.play(SfxEvent.REMOTE_OK)
                    PanelRepository.showRemoteMsg(sig.msg)
                }
                is Signal.GameAlert -> onGameAlert(sig)
                is Signal.AwayStopped -> onAwayStopped(sig.reason)
                is Signal.Book -> {
                    TradeBook.receive(sig.msg)
                    QuestBook.receive(sig.msg, System.currentTimeMillis())
                }
                else -> {}
            }
        }
    }

    /** 上鉤後等物品名稱（通常 1～2 秒），由 [Signal.Loot] 報出；等不到才只說上鉤了 */
    private fun onCatch() {
        if (System.currentTimeMillis() - lootAtMs < 1_000) return
        catchJob?.cancel()
        catchJob = scope.launch {
            delay(4_000)
            alert("上鉤了", "這一竿沒有讀到物品", strong = false)
        }
    }

    private fun alert(title: String, body: String, strong: Boolean) {
        val prefs = PanelRepository.prefs.value
        if (prefs.voice && ttsReady) {
            tts?.speak(title, TextToSpeech.QUEUE_ADD, null, title)
        }
        if (prefs.vibrate) vibrate(strong)
        notify(title, body)
    }

    private fun notify(title: String, body: String) {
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

    private fun vibrate(strong: Boolean) = Haptics.vibrate(this, strong)

    /** 急停結果顯示在常駐通知上，送達或失敗後 8 秒清掉 */
    private suspend fun watchStop() {
        var clearJob: kotlinx.coroutines.Job? = null
        PanelRepository.stop.collect { st ->
            val note = EstopShortcut.note(st) ?: return@collect
            clearJob?.cancel()
            stopNote = note
            updateNotification(linkWasAlive)
            if (st != StopState.SENDING) {
                clearJob = scope.launch {
                    delay(8_000)
                    stopNote = null
                    updateNotification(linkWasAlive)
                }
            }
        }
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
        val estop = PendingIntent.getService(
            this, 2, Intent(this, PanelService::class.java).setAction(ACTION_ESTOP),
            PendingIntent.FLAG_IMMUTABLE,
        )
        return NotificationCompat.Builder(this, CH_LINK)
            .setSmallIcon(R.drawable.ic_stat_panel)
            .setContentTitle(if (alive) "已連線主控台" else "等待主控台")
            .setContentText(stopNote ?: "Wi-Fi ${UdpLink.localIp()}:${Protocol.PORT}")
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            // 鎖定畫面也顯示，讓「緊急停止」不必解鎖就能按
            .setVisibility(NotificationCompat.VISIBILITY_PUBLIC)
            .setContentIntent(openAppIntent())
            .addAction(R.drawable.ic_tile_estop, "緊急停止", estop)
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
        const val ACTION_ESTOP = "com.esp32hud.panel.ESTOP"

        fun start(context: Context) {
            context.startForegroundService(Intent(context, PanelService::class.java))
        }

        fun stop(context: Context) {
            context.startService(Intent(context, PanelService::class.java).setAction(ACTION_STOP))
        }
    }
}
