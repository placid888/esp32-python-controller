package com.esp32hud.panel.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.OutlinedTextField
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.material3.TextButton
import androidx.compose.runtime.rememberCoroutineScope
import android.content.Intent
import androidx.compose.ui.platform.LocalContext
import com.esp32hud.panel.EspWake
import com.esp32hud.panel.GuideActivity
import com.esp32hud.panel.CastService
import com.esp32hud.panel.PrefsStore
import android.app.Activity
import android.media.projection.MediaProjectionManager
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import kotlinx.coroutines.launch
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.esp32hud.panel.GameViewClient
import com.esp32hud.panel.PanelRepository
import kotlinx.coroutines.delay

/** 工具 → 遠端：啟動魔獸、看畫面點滑鼠、送 Enter／Esc／方向鍵（選角色、按確認） */
@Composable
fun RemoteTab(now: Long) {
    val full by GameViewClient.full.collectAsStateWithLifecycle()
    val viewError by GameViewClient.error.collectAsStateWithLifecycle()
    val videoInfo by GameViewClient.videoInfo.collectAsStateWithLifecycle()
    val reply by PanelRepository.remoteMsg.collectAsStateWithLifecycle()
    var point by remember { mutableStateOf<Pair<Int, Int>?>(null) }
    val prefs by PanelRepository.prefs.collectAsStateWithLifecycle()
    val state by PanelRepository.state.collectAsStateWithLifecycle()
    var waking by remember { mutableStateOf(false) }
    var editHost by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    var fullscreen by remember { mutableStateOf(false) }
    var confirmWow by remember { mutableStateOf<WowAction?>(null) }

    DisposableEffect(Unit) {
        GameViewClient.acquire()
        onDispose {
            GameViewClient.release()
            PanelRepository.quietRemote("gview", "0")
        }
    }
    LaunchedEffect(prefs.viewQuality) {
        GameViewClient.clearZoom()
        while (true) {
            PanelRepository.quietRemote("gview", GameViewClient.fullArg())
            delay(3_000)
        }
    }

    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = 16.dp)) {
        // 喚醒不經主控台（電腦睡著時主控台不會回應），所以放在連線檢查之前
        SectionTitle("電腦", trailing = {
            TextButton(onClick = { editHost = true }) { Text("板子位址") }
        })
        FilledTonalButton(
            onClick = {
                waking = true
                scope.launch {
                    val msg = EspWake.wakeAll(prefs.espHost, prefs.wakerHost)
                    PanelRepository.showRemoteMsg(msg)
                    waking = false
                }
            },
            enabled = (prefs.espHost.isNotBlank() || prefs.wakerHost.isNotBlank()) && !waking,
            modifier = Modifier.fillMaxWidth().height(52.dp),
        ) { Text(if (waking) "正在喚醒…" else "喚醒電腦") }
        Hint(
            if (prefs.espHost.isBlank() && prefs.wakerHost.isBlank()) "還不知道板子的位址：連上主控台一次會自動記住主按鍵器，開機板請按右上角填。"
            else buildString {
                append("手機直接叫板子，不經主控台；手機要在同一個 Wi-Fi 或連 VPN 回家。")
                append(if (prefs.espHost.isNotBlank()) "\n睡眠喚醒：主按鍵器 ${prefs.espHost}" else "\n睡眠喚醒：未設定")
                append(if (prefs.wakerHost.isNotBlank()) "\n關機開機：開機板 ${prefs.wakerHost}" else "\n關機開機：未設定（S31 開機板）")
            }
        )

        SectionTitle("S31 攻略")
        val context = LocalContext.current
        FilledTonalButton(
            onClick = { context.startActivity(Intent(context, GuideActivity::class.java)) },
            modifier = Modifier.fillMaxWidth().height(52.dp),
        ) { Text("傳攻略到板子") }
        Hint("把圖片或文字放到 S31 的螢幕，遊戲中可以翻看。在相簿或瀏覽器按「分享」選「戰術副屏（S31 攻略）」也可以。")
        val s31Ready = prefs.wakerHost.isNotBlank() && PrefsStore.isValidPair(prefs.guideCode)
        CastSection(s31Ready)
        FirmwareSection(s31Ready)

        val ok = RemoteGate(now)

        confirmWow?.let { act ->
            AlertDialog(
                onDismissRequest = { confirmWow = null },
                title = { Text(act.title) },
                text = { Text(act.body) },
                confirmButton = {
                    TextButton(onClick = {
                        when (act) {
                            WowAction.Quit -> PanelRepository.remote("wowquit")
                            WowAction.Phone -> PanelRepository.remote("wowperf", "phone,${prefs.wowScale}")
                            WowAction.Full -> PanelRepository.remote("wowperf", "full")
                        }
                        confirmWow = null
                    }) { Text(act.confirm) }
                },
                dismissButton = { TextButton(onClick = { confirmWow = null }) { Text("取消") } },
            )
        }
        SectionTitle("魔獸")
        Button(
            onClick = { PanelRepository.remote("wowlaunch") },
            enabled = ok,
            modifier = Modifier.fillMaxWidth().height(52.dp),
        ) { Text("啟動魔獸") }
        Hint("透過 Battle.net 啟動；已經開著就切到最前面。Battle.net 要保持登入，密碼與驗證碼不會由程式輸入。")
        OutlinedButton(
            onClick = { confirmWow = WowAction.Quit },
            enabled = ok,
            modifier = Modifier.fillMaxWidth().padding(top = 8.dp).height(48.dp),
        ) { Text("關閉魔獸") }

        SectionTitle("遊戲效能")
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.fillMaxWidth()) {
            FilledTonalButton(
                onClick = { confirmWow = WowAction.Phone },
                enabled = ok,
                modifier = Modifier.weight(1f).height(48.dp),
            ) { Text("配合手機") }
            OutlinedButton(
                onClick = { confirmWow = WowAction.Full },
                enabled = ok,
                modifier = Modifier.weight(1f).height(48.dp),
            ) { Text("還原全速") }
        }
        Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.fillMaxWidth().padding(top = 8.dp)) {
            Text("3D 解析度", Modifier.weight(1f))
            OutlinedButton(
                onClick = { PanelRepository.updatePrefs { it.copy(wowScale = (it.wowScale - 5).coerceIn(30, 100)) } },
                modifier = Modifier.height(48.dp),
            ) { Text("－") }
            Text(
                "%.2f".format(prefs.wowScale / 100f),
                style = MaterialTheme.typography.titleMedium,
                modifier = Modifier.padding(horizontal = 12.dp),
            )
            OutlinedButton(
                onClick = { PanelRepository.updatePrefs { it.copy(wowScale = (it.wowScale + 5).coerceIn(30, 100)) } },
                modifier = Modifier.height(48.dp),
            ) { Text("＋") }
        }
        val realScale = state.control.wowScale
        if (realScale > 0) {
            val same = realScale == prefs.wowScale
            Text(
                if (same) "✓ 魔獸目前就是 %.2f".format(realScale / 100f)
                else "！魔獸目前是 %.2f，還沒換成 %.2f。按「配合手機」才會套用，自己重開遊戲不會變。".format(realScale / 100f, prefs.wowScale / 100f),
                style = MaterialTheme.typography.bodyMedium,
                color = if (same) Flag.Green else Flag.Yellow,
                modifier = Modifier.padding(top = 8.dp),
            )
        }
        Hint("配合手機：魔獸每秒最多 30 幀、3D 畫面用上面的解析度繪製（0.50＝一半，介面文字不受影響），並開啟手把支援。數字越大 3D 越清楚、內顯越吃力；高畫質建議 0.67。還原全速：改回第一次套用前的設定。兩者都會關閉魔獸、改設定再自動重開。")

        SectionTitle("畫面")
        val f = full
        Surface(
            color = MaterialTheme.colorScheme.surfaceContainer,
            shape = RoundedCornerShape(12.dp),
            modifier = Modifier.fillMaxWidth(),
        ) {
            if (f == null) {
                Box(Modifier.fillMaxWidth().aspectRatio(16f / 9f), contentAlignment = Alignment.Center) {
                    Text(
                        viewError.ifBlank { if (ok) "等待主控台傳來畫面…" else "連上主控台後會顯示遊戲畫面" },
                        style = MaterialTheme.typography.bodyMedium,
                        color = if (viewError.isBlank()) MaterialTheme.colorScheme.onSurfaceVariant else Flag.Red,
                    )
                }
            } else {
                FrameImage(
                    frame = f,
                    filter = FilterQuality.Low,
                    marks = listOfNotNull(point?.let { Mark(it.first, it.second, Flag.Green) }),
                    onTap = { x, y -> point = x to y },
                )
            }
        }
        val age = f?.let { ((now - it.atMs) / 1000).coerceAtLeast(0) }
        Text(
            when {
                f == null -> "點畫面選位置，再按下面的按鈕點擊"
                point != null -> "已選 (${point!!.first}, ${point!!.second}) · ${if (age == 0L) "畫面剛更新" else "畫面 $age 秒前"}"
                else -> "點畫面選位置 · ${if (age == 0L) "剛更新" else "$age 秒前"}"
            },
            style = MaterialTheme.typography.labelMedium,
            fontFamily = if (point != null) FontFamily.Monospace else null,
            color = if (age != null && age > 5) Flag.Yellow else MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.padding(top = 6.dp),
        )
        if (videoInfo.isNotBlank() && prefs.viewQuality != 0) {
            Text(
                videoInfo,
                style = MaterialTheme.typography.labelMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        FullscreenButton(enabled = f != null) { fullscreen = true }
        ViewQualityRow(prefs.viewQuality) { q -> PanelRepository.updatePrefs { it.copy(viewQuality = q) } }
        NetTestRow(prefs.viewQuality) { q -> PanelRepository.updatePrefs { it.copy(viewQuality = q) } }

        SectionTitle("滑鼠")
        val p = point
        val canClick = ok && p != null
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.fillMaxWidth()) {
            Button(
                onClick = { p?.let { PanelRepository.remote("mouse", "${it.first},${it.second},left") } },
                enabled = canClick,
                modifier = Modifier.weight(1f).height(52.dp),
            ) { Text("點一下") }
            FilledTonalButton(
                onClick = { p?.let { PanelRepository.remote("mouse", "${it.first},${it.second},double") } },
                enabled = canClick,
                modifier = Modifier.weight(1f).height(52.dp),
            ) { Text("點兩下") }
            OutlinedButton(
                onClick = { p?.let { PanelRepository.remote("mouse", "${it.first},${it.second},right") } },
                enabled = canClick,
                modifier = Modifier.weight(1f).height(52.dp),
            ) { Text("右鍵") }
        }
        Hint("游標會移到綠色十字的位置再點擊；戰鬥中不開放。")

        SectionTitle("按鍵")
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.fillMaxWidth()) {
            for ((label, key) in listOf("Enter" to "enter", "Esc" to "esc", "↑" to "up", "↓" to "down")) {
                FilledTonalButton(
                    onClick = { PanelRepository.remote("gkey", key) },
                    enabled = ok,
                    modifier = Modifier.weight(1f).height(48.dp),
                ) { Text(label, maxLines = 1) }
            }
        }
        Hint("選角色：用 ↑ ↓ 或點清單裡的角色，再按 Enter 進入遊戲。")

        if (reply.second.isNotBlank()) {
            Text(
                "主控台：${reply.second}",
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(top = 16.dp),
            )
        }
        Spacer(Modifier.height(24.dp))
    }

    if (fullscreen) {
        val age = full?.let { ((now - it.atMs) / 1000).coerceAtLeast(0) }
        val st by PanelRepository.state.collectAsStateWithLifecycle()
        val ok = st.linkAlive(now) && st.control.known && st.control.allowed
        GameViewerDialog(
            frame = full,
            marks = listOfNotNull(point?.let { Mark(it.first, it.second, Flag.Green) }),
            status = point?.let { "已選 (${it.first}, ${it.second}) · ${ageText(age)}" } ?: "點畫面選位置 · ${ageText(age)}",
            onTap = { x, y -> point = x to y },
            onClose = { fullscreen = false },
            gamepad = true,
            actions = {
                val p = point
                for ((label, how) in listOf("點一下" to "left", "點兩下" to "double", "右鍵" to "right")) {
                    FilledTonalButton(
                        onClick = { p?.let { PanelRepository.remote("mouse", "${it.first},${it.second},$how") } },
                        enabled = ok && p != null,
                        modifier = Modifier.padding(start = 8.dp).height(48.dp),
                    ) { Text(label) }
                }
            },
        )
    }

    if (editHost) {
        EspHostDialog(prefs.espHost, prefs.wakerHost) { result ->
            editHost = false
            if (result != null) PanelRepository.updatePrefs { it.copy(espHost = result.first, wakerHost = result.second) }
        }
    }
}

@Composable
private fun EspHostDialog(esp: String, waker: String, onDone: (Pair<String, String>?) -> Unit) {
    var a by remember { mutableStateOf(esp) }
    var b by remember { mutableStateOf(waker) }
    // 空白 = 不用這塊板子
    fun ok(t: String) = t.isEmpty() || EspWake.hostOf(t) != null
    val valid = ok(a) && ok(b)
    AlertDialog(
        onDismissRequest = { onDone(null) },
        title = { Text("板子位址") },
        text = {
            Column {
                Text("主按鍵器：電腦睡眠時用 USB 叫醒，連上主控台會自動更新。", style = MaterialTheme.typography.bodyMedium)
                OutlinedTextField(
                    value = a,
                    onValueChange = { a = it.trim() },
                    singleLine = true,
                    isError = !ok(a),
                    label = { Text("主按鍵器 IP") },
                    placeholder = { Text("192.168.1.50") },
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
                    modifier = Modifier.fillMaxWidth().padding(top = 8.dp),
                )
                Text(
                    "開機板（S31）：網孔接基座，筆電關機時送開機封包。IP 看開機板開機訊息或路由器。",
                    style = MaterialTheme.typography.bodyMedium,
                    modifier = Modifier.padding(top = 16.dp),
                )
                OutlinedTextField(
                    value = b,
                    onValueChange = { b = it.trim() },
                    singleLine = true,
                    isError = !ok(b),
                    label = { Text("開機板 IP（可留空）") },
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
                    modifier = Modifier.fillMaxWidth().padding(top = 8.dp),
                )
            }
        },
        confirmButton = {
            TextButton(
                onClick = { onDone((EspWake.hostOf(a) ?: "") to (EspWake.hostOf(b) ?: "")) },
                enabled = valid,
            ) { Text("儲存") }
        },
        dismissButton = { TextButton(onClick = { onDone(null) }) { Text("取消") } },
    )
}

@Composable
private fun Hint(text: String) {
    Text(
        text,
        style = MaterialTheme.typography.labelMedium,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        modifier = Modifier.padding(top = 8.dp),
    )
}

private enum class WowAction(val title: String, val body: String, val confirm: String, val arg: String) {
    Quit("關閉魔獸？", "會直接關閉遊戲，人物會離線。", "關閉", ""),
    Phone(
        "改成配合手機？",
        "魔獸會先關閉、改設定後自動重開，需要重新選角色。之後每秒最多 30 幀、3D 畫面依設定的解析度繪製。",
        "套用並重開",
        "phone",
    ),
    Full("還原全速？", "魔獸會先關閉、改回原本的設定後自動重開，需要重新選角色。", "還原並重開", "full"),
}

/** 手機畫面 → S31 */
@Composable
private fun CastSection(ready: Boolean) {
    val context = LocalContext.current
    val cast by CastService.ui.collectAsStateWithLifecycle()
    val ask = rememberLauncherForActivityResult(ActivityResultContracts.StartActivityForResult()) { r ->
        val grant = r.data
        if (r.resultCode == Activity.RESULT_OK && grant != null) CastService.start(context, grant)
    }
    SectionTitle("手機畫面")
    if (cast.on) {
        OutlinedButton(
            onClick = { CastService.stop(context) },
            modifier = Modifier.fillMaxWidth().height(52.dp),
        ) { Text("停止傳送") }
    } else {
        FilledTonalButton(
            onClick = {
                if (ready) ask.launch(context.getSystemService(MediaProjectionManager::class.java).createScreenCaptureIntent())
                else context.startActivity(Intent(context, GuideActivity::class.java))
            },
            modifier = Modifier.fillMaxWidth().height(52.dp),
        ) { Text(if (ready) "把手機畫面傳到 S31" else "先填 S31 的位址和配對碼") }
    }
    if (cast.message.isNotBlank()) {
        Text(
            cast.message,
            style = MaterialTheme.typography.bodyMedium,
            color = if (cast.error) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.primary,
            modifier = Modifier.padding(top = 8.dp),
        )
    }
    Hint("手機打橫會比較大。通知和密碼也會一起顯示；影片 App 可能因版權保護變成全黑。沒有聲音。")
}
