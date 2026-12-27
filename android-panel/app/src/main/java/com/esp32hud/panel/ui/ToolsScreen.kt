package com.esp32hud.panel.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.PrimaryScrollableTabRow
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Surface
import androidx.compose.material3.Tab
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.esp32hud.panel.Control
import com.esp32hud.panel.FishConfig
import com.esp32hud.panel.PanelRepository

/** 工具：遙控主控台的連線、戰鬥設定、釣魚與生活專業 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ToolsScreen(now: Long) {
    var tab by rememberSaveable { mutableIntStateOf(0) }
    // 抓點目標：在「按鍵」頁點「重新抓點」會帶過來
    var pickTarget by rememberSaveable { mutableStateOf("") }
    val tabs = listOf("主機", "遠端", "任務", "練專業", "畫面", "按鍵", "戰術", "釣魚", "專業", "技能", "分析", "離開")
    Column(Modifier.fillMaxSize()) {
        PrimaryScrollableTabRow(
            selectedTabIndex = tab,
            containerColor = MaterialTheme.colorScheme.background,
            edgePadding = 0.dp,
        ) {
            tabs.forEachIndexed { i, t ->
                Tab(selected = tab == i, onClick = { tab = i }, text = { Text(t, maxLines = 1) })
            }
        }
        when (tab) {
            0 -> HostTab(now)
            1 -> RemoteTab(now)
            2 -> QuestTab(now)
            3 -> TradeTab(now)
            4 -> ScreenTab(now, pickTarget) { pickTarget = it }
            5 -> KeysTab(now) {
                pickTarget = it
                tab = 4
            }
            6 -> TacticsTab(now) {
                pickTarget = it
                tab = 4
            }
            7 -> FishScreen(now)
            8 -> ProfessionTab(now)
            9 -> SkillTab(now)
            10 -> AnalysisTab(now)
            else -> AwayTab(now)
        }
    }
}

/** 遙控可用與否：沒連上、舊版主控台、或主控台未開放時給出原因 */
@Composable
fun RemoteGate(now: Long): Boolean {
    val state by PanelRepository.state.collectAsStateWithLifecycle()
    val c = state.control
    val reason = when {
        !state.linkAlive(now) -> "還沒連上主控台，下面的操作暫時無法使用。"
        !c.known -> "這版主控台不支援手機遙控，請更新主控台。"
        !c.allowed -> "主控台沒有開放手機遙控：到主控台「設定 → 📲 多機顯示」勾選「允許手機遙控主控台」。"
        else -> null
    }
    if (reason != null) {
        Surface(
            color = MaterialTheme.colorScheme.surfaceContainer,
            shape = RoundedCornerShape(12.dp),
            modifier = Modifier.fillMaxWidth().padding(top = 12.dp),
        ) {
            Text(
                reason,
                style = MaterialTheme.typography.bodyMedium,
                color = Flag.Yellow,
                modifier = Modifier.padding(14.dp),
            )
        }
    }
    return reason == null
}

@Composable
private fun HostTab(now: Long) {
    val state by PanelRepository.state.collectAsStateWithLifecycle()
    val c = state.control
    var confirmDisconnect by remember { mutableStateOf(false) }

    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = 16.dp)) {
        val ok = RemoteGate(now)

        SectionTitle("ESP32 送鍵主機")
        val (connText, connColor) = when {
            c.dryRun -> "模擬模式（不送實體按鍵）" to Flag.Yellow
            c.conn == 2 -> "已連線" to Flag.Green
            c.conn == 1 -> "等待回覆" to Flag.Yellow
            else -> "未連線" to MaterialTheme.colorScheme.onSurfaceVariant
        }
        Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
            TowerRow("狀態", connText, connColor)
            TowerRow("位址", c.host.ifBlank { "—" }, MaterialTheme.colorScheme.onSurface)
            TowerRow(
                "最近回覆",
                if (c.ackS < 0) "—" else "${c.ackS} 秒前",
                if (c.ackS in 0..5) Flag.Green else MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        Spacer(Modifier.height(12.dp))
        if (c.udpOpen) {
            Button(
                onClick = { confirmDisconnect = true },
                enabled = ok,
                modifier = Modifier.fillMaxWidth().heightIn(min = 56.dp),
                colors = ButtonDefaults.buttonColors(containerColor = Flag.Red, contentColor = Color.White),
            ) { Text("中斷連線", style = MaterialTheme.typography.titleMedium) }
        } else {
            Button(
                onClick = { PanelRepository.remote("udp_connect") },
                enabled = ok && !c.dryRun,
                modifier = Modifier.fillMaxWidth().heightIn(min = 56.dp),
                colors = ButtonDefaults.buttonColors(containerColor = Flag.Green, contentColor = Color.Black),
            ) { Text("連線 ESP32", style = MaterialTheme.typography.titleMedium) }
        }
        Spacer(Modifier.height(8.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            FilledTonalButton(
                onClick = { PanelRepository.remote("ping") },
                enabled = ok && (c.udpOpen || c.dryRun),
                modifier = Modifier.weight(1f).heightIn(min = 52.dp),
            ) { Text("Ping") }
            FilledTonalButton(
                onClick = { PanelRepository.remote("release_all") },
                enabled = ok && (c.udpOpen || c.dryRun),
                modifier = Modifier.weight(1f).heightIn(min = 52.dp),
            ) { Text("放開全部按鍵") }
        }

        Spacer(Modifier.height(12.dp))
        Label("輸出模式（中斷連線後才能切換）")
        SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
            listOf(false to "實機輸出", true to "模擬").forEachIndexed { i, (dry, label) ->
                SegmentedButton(
                    selected = c.dryRun == dry,
                    onClick = { if (c.dryRun != dry) PanelRepository.remote("out_mode", if (dry) "dry" else "normal") },
                    enabled = ok && !c.udpOpen,
                    shape = SegmentedButtonDefaults.itemShape(i, 2),
                ) { Text(label) }
            }
        }

        SectionTitle("戰鬥設定")
        Label("開戰方式")
        SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
            listOf("auto" to "自動開戰", "manual_first_hit" to "手動第一下").forEachIndexed { i, (id, label) ->
                SegmentedButton(
                    selected = c.combatMode == id,
                    onClick = { if (c.combatMode != id) PanelRepository.remote("combat_mode", id) },
                    enabled = ok,
                    shape = SegmentedButtonDefaults.itemShape(i, 2),
                ) { Text(label) }
            }
        }
        Spacer(Modifier.height(4.dp))
        PrefSwitch(
            "只在魔獸前景時送鍵",
            "切到別的視窗時自動暫停，避免按鍵打進聊天框",
            c.fgGuard,
            enabled = ok,
        ) { PanelRepository.remote("fg_guard", if (it) "1" else "0") }
        PrefSwitch("AoE 提示音", "主控台切換群怪模式時嗶一聲", c.aoeBeep, enabled = ok) {
            PanelRepository.remote("aoe_beep", if (it) "1" else "0")
        }
        PrefSwitch(
            "主控台啟動時自動連線",
            "下次打開主控台就自動初始化 ESP32，不用再碰電腦",
            c.autoUdp,
            enabled = ok,
        ) { PanelRepository.remote("auto_udp", if (it) "1" else "0") }
        Spacer(Modifier.height(16.dp))
    }

    if (confirmDisconnect) {
        AlertDialog(
            onDismissRequest = { confirmDisconnect = false },
            title = { Text("中斷 ESP32？") },
            text = { Text("會停止戰鬥循環、生活專業節拍器與採集，並放開所有按鍵。") },
            confirmButton = {
                TextButton(onClick = {
                    confirmDisconnect = false
                    PanelRepository.remote("udp_disconnect")
                }) { Text("中斷", color = Flag.Red) }
            },
            dismissButton = { TextButton(onClick = { confirmDisconnect = false }) { Text("取消") } },
        )
    }
}

/** 釣魚頁下半：遙控工具與參數 */
@Composable
fun FishRemote(now: Long, c: Control) {
    var confirmReset by remember { mutableStateOf(false) }
    val ok = RemoteGate(now)

    SectionTitle("釣魚工具")
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        FilledTonalButton(
            onClick = { PanelRepository.remote("fish_status") },
            enabled = ok,
            modifier = Modifier.weight(1f).heightIn(min = 52.dp),
        ) { Text("刷新狀態") }
        FilledTonalButton(
            onClick = { PanelRepository.remote("fish_sub") },
            enabled = ok,
            modifier = Modifier.weight(1f).heightIn(min = 52.dp),
        ) { Text("訂閱即時水花") }
    }
    Spacer(Modifier.height(8.dp))
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        FilledTonalButton(
            onClick = { PanelRepository.remote("fish_trash") },
            enabled = ok,
            modifier = Modifier.weight(1f).heightIn(min = 52.dp),
        ) { Text("清廢物") }
        OutlinedButton(
            onClick = { confirmReset = true },
            enabled = ok,
            modifier = Modifier.weight(1f).heightIn(min = 52.dp),
        ) { Text("統計歸零") }
    }

    FishAudio(ok, c)

    SectionTitle("釣魚參數")
    // 草稿：主控台值變了且使用者沒在編輯時才跟著更新
    var draft by remember { mutableStateOf(c.fish) }
    var dirty by remember { mutableStateOf(false) }
    LaunchedEffect(c.fish) { if (!dirty) draft = c.fish }
    val set: (FishConfig) -> Unit = { draft = it; dirty = true }
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        NumberField("水花門檻", draft.threshold, Modifier.weight(1f)) { set(draft.copy(threshold = it.coerceIn(1, 32767))) }
        NumberField("上餌間隔 秒", draft.lureIntervalS, Modifier.weight(1f)) { set(draft.copy(lureIntervalS = it.coerceIn(0, 86400))) }
    }
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        NumberField("目標竿數", draft.maxCasts, Modifier.weight(1f)) { set(draft.copy(maxCasts = it.coerceIn(0, 9999))) }
        NumberField("目標上鉤", draft.maxCatches, Modifier.weight(1f)) { set(draft.copy(maxCatches = it.coerceIn(0, 9999))) }
    }
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        NumberField("每幾竿開物", draft.openEvery, Modifier.weight(1f)) { set(draft.copy(openEvery = it.coerceIn(0, 9999))) }
        NumberField("每幾竿清廢", draft.trashEvery, Modifier.weight(1f)) { set(draft.copy(trashEvery = it.coerceIn(0, 9999))) }
    }
    Text(
        "按鍵（空白＝主控台預設鍵）",
        style = MaterialTheme.typography.labelMedium,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        modifier = Modifier.padding(top = 8.dp),
    )
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        KeyField("甩竿", draft.castKey, Modifier.weight(1f)) { set(draft.copy(castKey = it)) }
        KeyField("互動", draft.interactKey, Modifier.weight(1f)) { set(draft.copy(interactKey = it)) }
        KeyField("魚餌", draft.lureKey, Modifier.weight(1f)) { set(draft.copy(lureKey = it)) }
    }
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        KeyField("開物", draft.openKey, Modifier.weight(1f)) { set(draft.copy(openKey = it)) }
        KeyField("清廢", draft.trashKey, Modifier.weight(1f)) { set(draft.copy(trashKey = it)) }
        Spacer(Modifier.weight(1f))
    }
    Spacer(Modifier.height(8.dp))
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        OutlinedButton(
            onClick = { draft = c.fish; dirty = false },
            enabled = dirty,
            modifier = Modifier.weight(1f).heightIn(min = 52.dp),
        ) { Text("還原") }
        Button(
            onClick = {
                if (PanelRepository.remoteFishConfig(draft)) dirty = false
            },
            enabled = ok && dirty,
            modifier = Modifier.weight(1f).heightIn(min = 52.dp),
        ) { Text("儲存並推送") }
    }
    Text(
        "竿數、上鉤、開物、清廢填 0 表示不限或不做。按鍵填遊戲裡綁的鍵，例如 f、8、shift+1。",
        style = MaterialTheme.typography.labelMedium,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        modifier = Modifier.padding(top = 8.dp),
    )

    if (confirmReset) {
        AlertDialog(
            onDismissRequest = { confirmReset = false },
            title = { Text("釣魚統計歸零？") },
            text = { Text("竿數、上鉤數與拾取紀錄都會清空，無法復原。") },
            confirmButton = {
                TextButton(onClick = {
                    confirmReset = false
                    PanelRepository.remote("fish_reset")
                }) { Text("歸零", color = Flag.Red) }
            },
            dismissButton = { TextButton(onClick = { confirmReset = false }) { Text("取消") } },
        )
    }
}

@Composable
private fun ProfessionTab(now: Long) {
    val state by PanelRepository.state.collectAsStateWithLifecycle()
    val c = state.control

    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = 16.dp)) {
        val ok = RemoteGate(now)
        val canSend = c.udpOpen || c.dryRun

        SectionTitle("批量加工節拍器")
        var key by rememberSaveable { mutableStateOf("") }
        var count by rememberSaveable { mutableIntStateOf(0) }
        var ms by rememberSaveable { mutableIntStateOf(0) }
        // 第一次拿到主控台的值時帶入
        LaunchedEffect(c.known) {
            if (c.known && key.isEmpty()) {
                key = c.profKey
                count = c.profCount
                ms = c.profMs
            }
        }
        Surface(color = MaterialTheme.colorScheme.surfaceContainer, shape = RoundedCornerShape(16.dp)) {
            Column(Modifier.fillMaxWidth().padding(16.dp)) {
                Row(verticalAlignment = Alignment.Bottom) {
                    Text(
                        "${c.profDone}",
                        style = MaterialTheme.typography.displayMedium,
                        color = if (c.profRunning) Flag.Green else MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    Text(
                        if (c.profTotal > 0) " / ${c.profTotal} 次" else " 次 · 未啟動",
                        style = MaterialTheme.typography.titleMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.padding(bottom = 10.dp),
                    )
                }
                Spacer(Modifier.height(8.dp))
                Meter(
                    if (c.profTotal > 0) c.profDone.toFloat() / c.profTotal else 0f,
                    if (c.profRunning) Flag.Green else MaterialTheme.colorScheme.onSurfaceVariant,
                    height = 12.dp,
                )
            }
        }
        Spacer(Modifier.height(12.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            OutlinedTextField(
                value = key,
                onValueChange = { key = it.take(16) },
                label = { Text("按鍵") },
                singleLine = true,
                enabled = !c.profRunning,
                modifier = Modifier.weight(1f),
            )
            NumberField("次數 1~500", count, Modifier.weight(1f), enabled = !c.profRunning) { count = it }
            NumberField("間隔 ms", ms, Modifier.weight(1f), enabled = !c.profRunning) { ms = it }
        }
        Spacer(Modifier.height(8.dp))
        if (c.profRunning) {
            Button(
                onClick = { PanelRepository.remote("prof_stop") },
                enabled = ok,
                modifier = Modifier.fillMaxWidth().heightIn(min = 56.dp),
                colors = ButtonDefaults.buttonColors(containerColor = Flag.Red, contentColor = Color.White),
            ) { Text("停止節拍器", style = MaterialTheme.typography.titleMedium) }
        } else {
            val valid = key.isNotBlank() && count in 1..500 && ms in 500..30_000
            Button(
                onClick = { PanelRepository.remoteProfStart(key.trim(), count, ms) },
                enabled = ok && canSend && valid,
                modifier = Modifier.fillMaxWidth().heightIn(min = 56.dp),
            ) { Text("開始批量節拍", style = MaterialTheme.typography.titleMedium) }
            if (ok && !canSend) {
                NotConnectedHint()
            } else if (!valid) {
                Text(
                    "按鍵不可空白；次數 1~500；間隔 500~30000 毫秒。",
                    style = MaterialTheme.typography.labelMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(top = 4.dp),
                )
            }
        }

        SectionTitle("採集並上坐騎")
        Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
            TowerRow("坐騎鍵", c.gatherMount.ifBlank { "未設定（只採集）" }, MaterialTheme.colorScheme.onSurface)
            TowerRow("讀條等待", if (c.gatherMs > 0) "${c.gatherMs} ms" else "—", MaterialTheme.colorScheme.onSurface)
        }
        Spacer(Modifier.height(8.dp))
        Button(
            onClick = { PanelRepository.remote("gather") },
            enabled = ok && canSend && !c.gatherPending,
            modifier = Modifier.fillMaxWidth().heightIn(min = 56.dp),
            colors = ButtonDefaults.buttonColors(containerColor = Flag.Green, contentColor = Color.Black),
        ) {
            Text(if (c.gatherPending) "讀條中…" else "立即採集", style = MaterialTheme.typography.titleMedium)
        }
        if (ok && !canSend) NotConnectedHint()
        Spacer(Modifier.height(16.dp))
    }
}

@Composable
private fun NotConnectedHint() {
    Text(
        "ESP32 還沒連線：到「主機」分頁按「連線 ESP32」。",
        style = MaterialTheme.typography.labelMedium,
        color = Flag.Yellow,
        modifier = Modifier.padding(top = 6.dp),
    )
}

@Composable
private fun Label(text: String) {
    Text(text, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
    Spacer(Modifier.height(4.dp))
}

/** 整數輸入框：編輯中允許清空，清空視為 0 */
/** 單一按鍵欄位：最多 15 字元，不允許空白字元 */
@Composable
fun KeyField(label: String, value: String, modifier: Modifier = Modifier, onChange: (String) -> Unit) {
    OutlinedTextField(
        value = value,
        onValueChange = { t -> onChange(t.filterNot(Char::isWhitespace).take(15)) },
        label = { Text(label, maxLines = 1) },
        singleLine = true,
        modifier = modifier,
    )
}

@Composable
fun NumberField(
    label: String,
    value: Int,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    onChange: (Int) -> Unit,
) {
    var text by remember { mutableStateOf(value.toString()) }
    var focused by remember { mutableStateOf(false) }
    // 外部值變了（主控台同步、按「還原」、離開欄位後套用範圍）才跟著更新；編輯中不打斷使用者
    LaunchedEffect(value, focused) {
        if (!focused && text != value.toString()) text = value.toString()
    }
    OutlinedTextField(
        value = text,
        onValueChange = { t ->
            text = t.filter(Char::isDigit).take(6)
            onChange(text.toIntOrNull() ?: 0)
        },
        label = { Text(label, maxLines = 1) },
        singleLine = true,
        enabled = enabled,
        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
        modifier = modifier.onFocusChanged { focused = it.isFocused },
    )
}
