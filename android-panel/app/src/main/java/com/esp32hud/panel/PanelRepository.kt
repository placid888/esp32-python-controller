package com.esp32hud.panel

import android.content.Context
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update

/** 連線層對外的操作介面（由 UdpLink 實作） */
interface PanelSender {
    /** 回傳 false 表示還沒有主控台可送 */
    fun sendEvent(
        name: String,
        value: String? = null,
        critical: Boolean = false,
        reliable: Boolean = false,
    ): Boolean
}

/** 急停／停釣送出狀態 */
enum class StopState { IDLE, SENDING, CONFIRMED, FAILED }

/** App 全域狀態：服務寫入、畫面讀取 */
object PanelRepository {
    private val _state = MutableStateFlow(PanelState())
    val state: StateFlow<PanelState> = _state.asStateFlow()

    private val _history = MutableStateFlow<List<Report>>(emptyList())
    val history: StateFlow<List<Report>> = _history.asStateFlow()

    private val _prefs = MutableStateFlow(Prefs(pair = "000000"))
    val prefs: StateFlow<Prefs> = _prefs.asStateFlow()

    /** 本次連線以來的長時間節奏曲線（每 2 秒一點，最多 2 小時） */
    private val _session = MutableStateFlow<List<Int>>(emptyList())
    val session: StateFlow<List<Int>> = _session.asStateFlow()

    /** 配對視窗截止時間（epoch ms）：期間回應探測時附上配對碼 */
    private val _pairingUntil = MutableStateFlow(0L)
    val pairingUntil: StateFlow<Long> = _pairingUntil.asStateFlow()

    private val _stop = MutableStateFlow(StopState.IDLE)
    val stop: StateFlow<StopState> = _stop.asStateFlow()

    private val _serviceRunning = MutableStateFlow(false)
    val serviceRunning: StateFlow<Boolean> = _serviceRunning.asStateFlow()

    @Volatile
    var sender: PanelSender? = null

    private var prefsStore: PrefsStore? = null
    private var historyStore: HistoryStore? = null
    private var lastSessionPointMs = 0L

    fun init(context: Context) {
        if (prefsStore != null) return
        val app = context.applicationContext
        prefsStore = PrefsStore(app).also { _prefs.value = it.load() }
        SoundBoard.init(app)
        TradeBook.init(app)
        QuestBook.init(app, _prefs.value.offlineQuests)
        historyStore = HistoryStore(app).also { _history.value = it.load() }
    }

    fun setServiceRunning(on: Boolean) {
        _serviceRunning.value = on
    }

    fun reduce(block: (PanelState) -> Protocol.Result): List<Signal> {
        var signals: List<Signal> = emptyList()
        _state.update { old ->
            val r = block(old)
            signals = r.signals
            r.state
        }
        recordSessionPoint()
        // 記住 ESP32 的 IP：電腦睡著時主控台不會回應，喚醒要直接找 ESP32
        val esp = EspWake.hostOf(_state.value.control.host)
        if (esp != null && esp != _prefs.value.espHost) updatePrefs { it.copy(espHost = esp) }
        return signals
    }

    fun setPeer(peer: String) {
        if (_state.value.peer != peer) _state.update { it.copy(peer = peer) }
    }

    private fun recordSessionPoint() {
        val now = System.currentTimeMillis()
        if (now - lastSessionPointMs < 2_000) return
        lastSessionPointMs = now
        val s = _state.value
        if (!s.live.running) return
        _session.update { (it + s.live.apm).takeLast(3_600) }
    }

    fun clearLocalLog() {
        _state.update { it.copy(log = emptyList()) }
    }

    fun clearSession() {
        _session.value = emptyList()
    }

    /** 記下一筆遊戲警示（最多保留 40 筆） */
    /** 主控台的即時回覆（id 遞增，畫面用來跳提示） */
    private val _remoteMsg = MutableStateFlow(0L to "")
    val remoteMsg: StateFlow<Pair<Long, String>> = _remoteMsg.asStateFlow()

    fun showRemoteMsg(msg: String) {
        _remoteMsg.update { (it.first + 1) to msg }
    }

    fun addGameAlert(a: GameAlertItem) {
        _state.update { it.copy(gameAlerts = (listOf(a) + it.gameAlerts).take(40)) }
    }

    /** 背景心跳指令：不播按鈕音、不重送（例如收聽遊戲聲音的續約） */
    fun quietRemote(cmd: String, arg: String = ""): Boolean =
        sender?.sendEvent("rc", if (arg.isEmpty()) cmd else "$cmd:$arg") ?: false

    fun addReport(r: Report) {
        _history.update { list ->
            // report_full 與 report 合併前後可能各記一次，同一場只留最新
            val trimmed = if (list.isNotEmpty() && r.atMs - list.last().atMs < 2_500) list.dropLast(1) else list
            (trimmed + r).takeLast(HistoryStore.MAX)
        }
        historyStore?.save(_history.value)
    }

    fun deleteHistory() {
        _history.value = emptyList()
        historyStore?.save(emptyList())
    }

    fun updatePrefs(transform: (Prefs) -> Prefs) {
        _prefs.update(transform)
        prefsStore?.save(_prefs.value)
    }

    /** 任務攻略要不要存在手機裡；關掉就刪掉已經存的 */
    fun keepQuests(on: Boolean) {
        updatePrefs { it.copy(offlineQuests = on) }
        if (on) QuestBook.start() else QuestBook.delete()
    }

    fun regeneratePair() = updatePrefs { it.copy(pair = PrefsStore.newPair()) }

    fun openPairing(seconds: Int = 120) {
        _pairingUntil.value = System.currentTimeMillis() + seconds * 1_000L
    }

    fun closePairing() {
        _pairingUntil.value = 0
    }

    fun setStop(s: StopState) {
        _stop.value = s
    }

    // ---- 畫面操作 ----
    fun toggleCombat() = sender?.sendEvent("toggle_combat")
    fun toggleAoe() = sender?.sendEvent("toggle_aoe")
    fun setScene(id: String) = sender?.sendEvent("set_scene", id)
    fun setProfile(name: String) = sender?.sendEvent("set_profile", name)
    fun emergencyStop(): Boolean? {
        SoundBoard.play(SfxEvent.ESTOP)
        return sender?.sendEvent("emergency_stop", critical = true)
    }
    fun fishStop() = sender?.sendEvent("fish_stop", critical = true)
    fun fishLure() = sender?.sendEvent("fish_lure")
    fun fishOpen() = sender?.sendEvent("fish_open")

    /** 遙控主控台：`rc` 事件，參數格式「指令:參數」；回傳是否已送出 */
    fun remote(cmd: String, arg: String = ""): Boolean {
        val sent = sender?.sendEvent("rc", if (arg.isEmpty()) cmd else "$cmd:$arg", reliable = true) ?: false
        if (sent) SoundBoard.play(SfxEvent.TAP)
        return sent
    }

    fun remoteFishConfig(c: FishConfig): Boolean = remote(
        "fish_cfg",
        org.json.JSONObject()
            .put("thr", c.threshold).put("mc", c.maxCasts).put("mk", c.maxCatches)
            .put("li", c.lureIntervalS).put("oe", c.openEvery).put("te", c.trashEvery)
            .put("ck", c.castKey).put("ik", c.interactKey).put("lk", c.lureKey)
            .put("ok", c.openKey).put("tk", c.trashKey)
            .toString(),
    )

    /** 離開模式：開關與觸發警示 */
    fun remoteAway(on: Boolean, kinds: List<Int>): Boolean = remote(
        "away",
        org.json.JSONObject().put("on", on).put("k", org.json.JSONArray(kinds)).toString(),
    )

    /** 定時停止（分鐘，0 取消） */
    fun remoteTimer(minutes: Int): Boolean = remote("timer", minutes.toString())

    fun remoteProfStart(key: String, count: Int, ms: Int): Boolean = remote(
        "prof_start",
        org.json.JSONObject().put("key", key).put("n", count).put("ms", ms).toString(),
    )
}
