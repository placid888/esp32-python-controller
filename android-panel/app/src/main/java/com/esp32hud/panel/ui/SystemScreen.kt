package com.esp32hud.panel.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.KeyboardArrowDown
import androidx.compose.material.icons.outlined.KeyboardArrowUp
import androidx.compose.material3.Checkbox
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.PrimaryTabRow
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Tab
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.esp32hud.panel.PanelRepository
import com.esp32hud.panel.PanelService
import com.esp32hud.panel.PanelState
import com.esp32hud.panel.Prefs
import com.esp32hud.panel.Protocol
import com.esp32hud.panel.UdpLink

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SystemScreen(now: Long) {
    var tab by rememberSaveable { mutableIntStateOf(0) }
    val tabs = listOf("連線", "音效", "版面", "節點", "紀錄")
    Column(Modifier.fillMaxSize()) {
        PrimaryTabRow(selectedTabIndex = tab, containerColor = MaterialTheme.colorScheme.background) {
            tabs.forEachIndexed { i, t ->
                Tab(selected = tab == i, onClick = { tab = i }, text = { Text(t, maxLines = 1) })
            }
        }
        when (tab) {
            0 -> ConnectionTab(now)
            1 -> SoundTab()
            2 -> TilesTab()
            3 -> NodesTab()
            else -> LogTab()
        }
    }
}

@Composable
private fun ConnectionTab(now: Long) {
    val state by PanelRepository.state.collectAsStateWithLifecycle()
    val prefs by PanelRepository.prefs.collectAsStateWithLifecycle()
    val pairingUntil by PanelRepository.pairingUntil.collectAsStateWithLifecycle()
    val running by PanelRepository.serviceRunning.collectAsStateWithLifecycle()
    val ctx = LocalContext.current
    val pairingLeft = ((pairingUntil - now) / 1000).coerceAtLeast(0)

    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = 16.dp)) {
        SectionTitle("這支手機")
        Surface(color = MaterialTheme.colorScheme.surfaceContainer, shape = RoundedCornerShape(16.dp)) {
            Column(Modifier.fillMaxWidth().padding(16.dp)) {
                Text("配對碼", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                Text(
                    prefs.pair.chunked(3).joinToString(" "),
                    style = MaterialTheme.typography.displaySmall,
                    color = Flag.Yellow,
                )
                Spacer(Modifier.height(8.dp))
                Text(
                    "IP ${UdpLink.localIp()} · 連接埠 ${Protocol.PORT}",
                    style = MaterialTheme.typography.titleMedium,
                )
                Spacer(Modifier.height(4.dp))
                Text(
                    "在主控台「設定 → 📲 多機顯示」填入 IP 與配對碼，或按下方「允許配對」後在主控台按「掃描區網手機」自動加入。",
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                Spacer(Modifier.height(12.dp))
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    if (pairingLeft > 0) {
                        FilledTonalButton(
                            onClick = { PanelRepository.closePairing() },
                            modifier = Modifier.weight(1f).heightIn(min = 48.dp),
                        ) { Text("允許配對中 ${pairingLeft} 秒") }
                    } else {
                        FilledTonalButton(
                            onClick = { PanelRepository.openPairing() },
                            modifier = Modifier.weight(1f).heightIn(min = 48.dp),
                        ) { Text("允許配對 2 分鐘") }
                    }
                    OutlinedButton(
                        onClick = { PanelRepository.regeneratePair() },
                        modifier = Modifier.heightIn(min = 48.dp),
                    ) { Text("換新配對碼") }
                }
            }
        }

        SectionTitle("主控台")
        Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
            val alive = state.linkAlive(now)
            TowerRow(
                "狀態",
                when {
                    !running -> "連線服務已停止"
                    state.lastRxMs == 0L -> "尚未收到資料"
                    alive -> "連線中"
                    else -> "失聯 ${mmss(now - state.lastRxMs)}"
                },
                if (alive) Flag.Green else Flag.Red,
            )
            TowerRow("位址", state.peer.ifBlank { "—" }, MaterialTheme.colorScheme.onSurface)
        }
        Spacer(Modifier.height(8.dp))
        if (running) {
            OutlinedButton(onClick = { PanelService.stop(ctx) }, modifier = Modifier.heightIn(min = 48.dp)) {
                Text("結束連線服務")
            }
        } else {
            FilledTonalButton(onClick = { PanelService.start(ctx) }, modifier = Modifier.heightIn(min = 48.dp)) {
                Text("啟動連線服務")
            }
        }

        Profiles(state)

        SectionTitle("提醒與螢幕")
        PrefSwitch("語音提醒", "失聯、身分不符、上鉤時念出來", prefs.voice) { v ->
            PanelRepository.updatePrefs { it.copy(voice = v) }
        }
        PrefSwitch("震動提醒", "手機放口袋也感覺得到", prefs.vibrate) { v ->
            PanelRepository.updatePrefs { it.copy(vibrate = v) }
        }
        PrefSwitch("控制台自己換頁", "開打、釣魚、打完、有提醒時，和 S31 一樣換到那一頁", prefs.panelFollow) { v ->
            PanelRepository.updatePrefs { it.copy(panelFollow = v) }
        }
        PrefSwitch("螢幕常亮", "開著 App 時不自動關螢幕", prefs.keepScreenOn) { v ->
            PanelRepository.updatePrefs { it.copy(keepScreenOn = v) }
        }

        EstopShortcutSection()
        Spacer(Modifier.height(16.dp))
    }
}

@Composable
private fun Profiles(state: PanelState) {
    SectionTitle("角色設定檔")
    if (state.profiles.isEmpty()) {
        EmptyNote("連線後會列出主控台的設定檔。")
        return
    }
    if (state.live.running) {
        Text(
            "戰鬥循環執行中，主控台會拒絕切換；請先停止。",
            style = MaterialTheme.typography.bodyMedium,
            color = Flag.Yellow,
            modifier = Modifier.padding(bottom = 8.dp),
        )
    }
    Column {
        state.profiles.forEach { name ->
            val current = name == state.currentProfile
            Row(
                Modifier
                    .fillMaxWidth()
                    .heightIn(min = 52.dp)
                    .clickable(enabled = !current) { PanelRepository.setProfile(name) },
                verticalAlignment = Alignment.CenterVertically,
            ) {
                RadioButton(selected = current, onClick = null)
                Text(name, style = MaterialTheme.typography.bodyLarge, modifier = Modifier.padding(start = 12.dp))
            }
        }
    }
    OutlinedButton(
        onClick = { PanelRepository.remote("char_sync") },
        enabled = !state.live.running,
        modifier = Modifier.fillMaxWidth().padding(top = 8.dp).heightIn(min = 48.dp),
    ) { Text("依遊戲角色切換") }
    Text(
        "主控台會讀遊戲畫面的身分色條，切到同名設定檔；遊戲換角色時也會自動切換（要開 /eab 身分色條）。",
        style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        modifier = Modifier.padding(top = 4.dp),
    )
    ProfileAdminSection(state)
}

@Composable
fun PrefSwitch(
    title: String,
    desc: String,
    value: Boolean,
    enabled: Boolean = true,
    onChange: (Boolean) -> Unit,
) {
    ListItem(
        headlineContent = { Text(title) },
        supportingContent = { Text(desc) },
        trailingContent = { Switch(checked = value, onCheckedChange = onChange, enabled = enabled) },
        colors = ListItemDefaults.colors(containerColor = MaterialTheme.colorScheme.background),
        modifier = Modifier.clickable(enabled = enabled) { onChange(!value) },
    )
}

@Composable
private fun TilesTab() {
    val state by PanelRepository.state.collectAsStateWithLifecycle()
    val prefs by PanelRepository.prefs.collectAsStateWithLifecycle()
    val all = state.tilesAll
    if (all.isEmpty()) {
        Column(Modifier.padding(16.dp)) {
            EmptyNote("主控台開啟多機顯示並連上後，會送來全部資訊格，可在這裡挑選與排序。")
        }
        return
    }
    val chosen = prefs.tileIds.filter { id -> all.any { it.id == id } }
    val update: (Prefs, List<String>) -> Prefs = { p, ids -> p.copy(tileIds = ids) }

    LazyColumn(Modifier.fillMaxSize().padding(horizontal = 16.dp)) {
        item {
            SectionTitle(
                if (chosen.isEmpty()) "目前沿用主控台為 CYD 選的項目" else "已選 ${chosen.size} 項",
                trailing = {
                    if (chosen.isNotEmpty()) {
                        TextButton(onClick = { PanelRepository.updatePrefs { update(it, emptyList()) } }) {
                            Text("改回沿用")
                        }
                    }
                },
            )
            Text(
                "勾選要顯示在「實戰」頁的項目，用箭頭調整順序。手機可以顯示全部項目，不受 CYD 10 格限制。",
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(bottom = 8.dp),
            )
        }
        val ordered = chosen.mapNotNull { id -> all.firstOrNull { it.id == id } } + all.filter { it.id !in chosen }
        items(ordered, key = { it.id }) { t ->
            val idx = chosen.indexOf(t.id)
            val on = idx >= 0
            Row(
                Modifier.fillMaxWidth().heightIn(min = 52.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Checkbox(checked = on, onCheckedChange = { v ->
                    PanelRepository.updatePrefs { p ->
                        val ids = p.tileIds.filter { id -> all.any { it.id == id } }
                        update(p, if (v) ids + t.id else ids - t.id)
                    }
                })
                Column(Modifier.weight(1f)) {
                    Text(t.label, style = MaterialTheme.typography.titleSmall)
                    Text(
                        t.value,
                        style = MaterialTheme.typography.bodySmall,
                        color = Flag.ofCode(t.color),
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
                if (on) {
                    IconButton(onClick = { move(t.id, -1, all.map { it.id }) }, enabled = idx > 0) {
                        Icon(Icons.Outlined.KeyboardArrowUp, contentDescription = "上移 ${t.label}")
                    }
                    IconButton(onClick = { move(t.id, 1, all.map { it.id }) }, enabled = idx < chosen.lastIndex) {
                        Icon(Icons.Outlined.KeyboardArrowDown, contentDescription = "下移 ${t.label}")
                    }
                }
            }
        }
    }
}

private fun move(id: String, delta: Int, valid: List<String>) {
    PanelRepository.updatePrefs { p ->
        val ids = p.tileIds.filter { it in valid }.toMutableList()
        val i = ids.indexOf(id)
        val j = i + delta
        if (i < 0 || j !in ids.indices) return@updatePrefs p
        ids[i] = ids[j].also { ids[j] = ids[i] }
        p.copy(tileIds = ids)
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun NodesTab() {
    val state by PanelRepository.state.collectAsStateWithLifecycle()
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = 16.dp)) {
        SectionTitle(
            if (state.nodes.isEmpty()) "視覺節點" else
                "${state.nodes.count { it.matched }} / ${state.nodes.size} 命中 · ${"%.0f".format(state.scanHz)} Hz · 擷取 ${"%.1f".format(state.grabMs)} ms"
        )
        if (state.nodes.isEmpty()) {
            EmptyNote("視覺監控執行時，每個採色節點是否命中會即時顯示在這裡，方便找出哪個偵測點沒抓到。")
            return
        }
        FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            state.nodes.forEach { n ->
                Row(
                    Modifier
                        .background(MaterialTheme.colorScheme.surfaceContainer, RoundedCornerShape(8.dp))
                        .padding(horizontal = 10.dp, vertical = 8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Box(
                        Modifier.size(10.dp).background(
                            if (n.matched) Flag.Green else MaterialTheme.colorScheme.outline,
                            RoundedCornerShape(5.dp),
                        )
                    )
                    Text(
                        n.name,
                        style = MaterialTheme.typography.labelLarge,
                        color = if (n.matched) MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.padding(start = 8.dp),
                    )
                }
            }
        }
        Spacer(Modifier.height(16.dp))
    }
}

@Composable
private fun LogTab() {
    val state by PanelRepository.state.collectAsStateWithLifecycle()
    val listState = rememberLazyListState()
    LaunchedEffect(state.log.size) {
        if (state.log.isNotEmpty()) listState.animateScrollToItem(state.log.lastIndex)
    }
    if (state.log.isEmpty()) {
        Column(Modifier.padding(16.dp)) { EmptyNote("主控台的操作紀錄會即時出現在這裡（最近 200 行）。") }
        return
    }
    LazyColumn(Modifier.fillMaxSize().padding(horizontal = 16.dp), state = listState) {
        item {
            SectionTitle("最近 ${state.log.size} 行", trailing = {
                TextButton(
                    onClick = {
                        PanelRepository.clearLocalLog()
                        if (state.control.allowed) PanelRepository.remote("log_clear")
                    },
                ) { Text(if (state.control.allowed) "清除（含主控台）" else "清除") }
            })
        }
        items(state.log) { line ->
            val color = when {
                line.contains("錯誤") || line.contains("失敗") -> Flag.Red
                line.contains("警告") || line.contains("⚠") -> Flag.Yellow
                else -> MaterialTheme.colorScheme.onSurface
            }
            Text(
                line,
                style = MaterialTheme.typography.bodySmall,
                color = color,
                modifier = Modifier.padding(vertical = 4.dp),
            )
        }
    }
}
