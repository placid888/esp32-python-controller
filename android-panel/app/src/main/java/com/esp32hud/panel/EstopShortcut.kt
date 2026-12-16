package com.esp32hud.panel

import android.app.StatusBarManager
import android.content.ComponentName
import android.content.Context
import android.graphics.drawable.Icon
import android.os.Build
import android.os.VibrationEffect
import android.os.Vibrator
import android.os.VibratorManager
import android.service.quicksettings.Tile
import android.service.quicksettings.TileService
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.launch

/** 震動：服務提醒與鎖定畫面急停共用 */
object Haptics {
    fun vibrate(ctx: Context, strong: Boolean) {
        val v: Vibrator = if (Build.VERSION.SDK_INT >= 31) {
            ctx.getSystemService(VibratorManager::class.java).defaultVibrator
        } else {
            @Suppress("DEPRECATION")
            ctx.getSystemService(Context.VIBRATOR_SERVICE) as Vibrator
        }
        val pattern = if (strong) longArrayOf(0, 300, 150, 300, 150, 300) else longArrayOf(0, 120, 80, 120)
        v.vibrate(VibrationEffect.createWaveform(pattern, -1))
    }
}

/** 不開 App 的急停入口（通知按鈕、快速設定磚）共用的動作與文字 */
object EstopShortcut {
    /** 送出急停；回傳 true 表示已開始送（之後看 [PanelRepository.stop] 是否確認） */
    fun fire(ctx: Context): Boolean {
        val sent = PanelRepository.emergencyStop() == true
        if (PanelRepository.prefs.value.vibrate) Haptics.vibrate(ctx, strong = !sent)
        return sent
    }

    /** 急停狀態 → 通知／磚上的短句；IDLE 不顯示 */
    fun note(s: StopState): String? = when (s) {
        StopState.IDLE -> null
        StopState.SENDING -> "急停送出中…"
        StopState.CONFIRMED -> "急停已送達主控台"
        StopState.FAILED -> "急停未送達：主控台沒回應"
    }

    /** 快速設定磚副標題（Android 10 以上才顯示） */
    fun tileSubtitle(serviceRunning: Boolean, s: StopState): String = when {
        !serviceRunning -> "連線服務未啟動"
        s == StopState.SENDING -> "送出中…"
        s == StopState.CONFIRMED -> "已送達"
        s == StopState.FAILED -> "未送達"
        else -> "戰術副屏"
    }

    /** Android 13 以上可直接請系統把磚加進快速設定；舊版回傳 false，請使用者手動加 */
    fun requestAddTile(ctx: Context, onResult: (String) -> Unit): Boolean {
        if (Build.VERSION.SDK_INT < 33) return false
        val sbm = ctx.getSystemService(StatusBarManager::class.java) ?: return false
        sbm.requestAddTileService(
            ComponentName(ctx, EstopTileService::class.java),
            "緊急停止",
            Icon.createWithResource(ctx, R.drawable.ic_tile_estop),
            ctx.mainExecutor,
        ) { code ->
            onResult(
                when (code) {
                    StatusBarManager.TILE_ADD_REQUEST_RESULT_TILE_ADDED -> "已加入快速設定"
                    StatusBarManager.TILE_ADD_REQUEST_RESULT_TILE_ALREADY_ADDED -> "快速設定裡已經有了"
                    StatusBarManager.TILE_ADD_REQUEST_RESULT_TILE_NOT_ADDED -> "沒有加入"
                    else -> "系統拒絕加入，請手動編輯快速設定"
                }
            )
        }
        return true
    }
}

/**
 * 快速設定「緊急停止」磚：下拉通知列即可急停，鎖定時也不必先解鎖
 * （停止是安全方向的操作，所以不呼叫 unlockAndRun）。
 * 只有連線服務在跑時可按；服務沒開時磚顯示為不可用。
 */
class EstopTileService : TileService() {
    private var scope: CoroutineScope? = null
    private var watch: Job? = null

    override fun onStartListening() {
        super.onStartListening()
        val sc = CoroutineScope(SupervisorJob() + Dispatchers.Main)
        scope = sc
        watch = sc.launch {
            combine(PanelRepository.serviceRunning, PanelRepository.stop) { run, st -> run to st }
                .collect { (run, st) -> refresh(run, st) }
        }
    }

    override fun onStopListening() {
        scope?.cancel()
        scope = null
        watch = null
        super.onStopListening()
    }

    override fun onClick() {
        super.onClick()
        if (!PanelRepository.serviceRunning.value) return
        EstopShortcut.fire(this)
        refresh(true, PanelRepository.stop.value)
    }

    private fun refresh(running: Boolean, st: StopState) {
        val t = qsTile ?: return
        t.state = if (running) Tile.STATE_ACTIVE else Tile.STATE_UNAVAILABLE
        t.label = "緊急停止"
        if (Build.VERSION.SDK_INT >= 29) t.subtitle = EstopShortcut.tileSubtitle(running, st)
        t.updateTile()
    }
}
