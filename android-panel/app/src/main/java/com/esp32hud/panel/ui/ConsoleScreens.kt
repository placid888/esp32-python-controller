package com.esp32hud.panel.ui

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExposedDropdownMenuBox
import androidx.compose.material3.ExposedDropdownMenuDefaults
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.MenuAnchorType
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.esp32hud.panel.Analysis
import com.esp32hud.panel.Control
import com.esp32hud.panel.FightReport
import com.esp32hud.panel.PanelRepository
import com.esp32hud.panel.SkillCalc
import com.esp32hud.panel.WowLog
import java.util.Locale

// ───────────────────────── 釣魚喇叭 ─────────────────────────

/** 釣魚頁：Windows 預設喇叭切到 ESP32 釣魚喇叭／還原 */
@Composable
fun FishAudio(ok: Boolean, c: Control) {
    SectionTitle("釣魚喇叭")
    Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
        TowerRow(
            "目前預設",
            c.audioCur.ifBlank { "—" },
            if (c.audioIsEsp) Flag.Green else MaterialTheme.colorScheme.onSurface,
        )
        TowerRow(
            "釣魚喇叭",
            if (c.audioEsp) "已偵測到" else "沒找到",
            if (c.audioEsp) Flag.Green else Flag.Yellow,
        )
    }
    Spacer(Modifier.height(8.dp))
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Button(
            onClick = { PanelRepository.remote("audio_esp") },
            enabled = ok && c.audioEsp && !c.audioIsEsp,
            modifier = Modifier.weight(1f).heightIn(min = 52.dp),
        ) { Text("切到釣魚喇叭") }
        FilledTonalButton(
            onClick = { PanelRepository.remote("audio_restore") },
            enabled = ok && c.audioCanRestore,
            modifier = Modifier.weight(1f).heightIn(min = 52.dp),
        ) { Text("還原原本喇叭") }
    }
    TextButton(onClick = { PanelRepository.remote("audio_refresh") }, enabled = ok) { Text("重新偵測裝置") }
    PrefSwitch("開釣自動切喇叭", "ESP32 開始釣魚時自動切到釣魚喇叭", c.bootAutoAudio, enabled = ok) {
        PanelRepository.remote("fish_boot_audio", if (it) "1" else "0")
    }
    PrefSwitch("開釣自動切遊戲音效", "開釣時送遊戲內的音效快捷鍵", c.syncGameSound, enabled = ok) {
        PanelRepository.remote("fish_game_sound", if (it) "1" else "0")
    }
}

// ───────────────────────── 戰報分析 ─────────────────────────

/** 工具 → 分析：主控台的戰鬥紀錄檔、跨場分析、WoWCombatLog */
@Composable
fun AnalysisTab(now: Long) {
    val state by PanelRepository.state.collectAsStateWithLifecycle()
    val a = state.analysis
    var confirmClear by remember { mutableStateOf(false) }

    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = 16.dp)) {
        val ok = RemoteGate(now)
        if (a == null) {
            if (ok) EmptyNote("主控台還沒送來分析資料；這版主控台若太舊請更新。")
            return@Column
        }

        SectionTitle("單場紀錄", trailing = {
            TextButton(onClick = { PanelRepository.remote("fight_scan") }, enabled = ok) { Text("重新掃描") }
        })
        if (a.files.isEmpty()) {
            EmptyNote("主控台的 combat_logs 裡沒有戰鬥紀錄。開過戰鬥循環後按「重新掃描」。")
        } else {
            FightPicker(a, ok)
            Spacer(Modifier.height(8.dp))
            a.report?.let { FightDetail(it) }
        }

        SectionTitle("跨場分析與最佳化")
        SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
            val cats = listOf("all" to "全部", "world" to "野外", "dungeon" to "副本", "pvp" to "PvP")
            cats.forEachIndexed { i, (id, label) ->
                SegmentedButton(
                    selected = a.category == id,
                    onClick = { PanelRepository.remote("opt_cat", id) },
                    enabled = ok,
                    shape = SegmentedButtonDefaults.itemShape(i, cats.size),
                ) { Text(label, maxLines = 1) }
            }
        }
        Spacer(Modifier.height(8.dp))
        FilledTonalButton(
            onClick = { PanelRepository.remote("opt_run") },
            enabled = ok,
            modifier = Modifier.fillMaxWidth().heightIn(min = 52.dp),
        ) { Text("重新分析") }
        if (a.optText.isNotBlank()) {
            Spacer(Modifier.height(8.dp))
            TextCard(a.optText)
        }
        if (a.hasTuning) {
            Spacer(Modifier.height(8.dp))
            Button(
                onClick = { PanelRepository.remote("opt_apply") },
                enabled = ok,
                modifier = Modifier.fillMaxWidth().heightIn(min = 52.dp),
            ) { Text("套用防連發建議到目前專精") }
            Hint("只會把冷卻調高、不會調低；主控台寫入前會自動備份。")
        }

        SectionTitle("紀錄保留")
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            KeepField(a.keepFiles, ok, Modifier.weight(1f))
            OutlinedButton(
                onClick = { PanelRepository.remote("fight_prune") },
                enabled = ok && a.keepFiles > 0,
                modifier = Modifier.weight(1f).heightIn(min = 52.dp),
            ) { Text("清理舊紀錄") }
        }
        Hint("保留最新 N 筆，0 表示不限。")
        Spacer(Modifier.height(8.dp))
        OutlinedButton(
            onClick = { confirmClear = true },
            enabled = ok && !a.recording && a.files.isNotEmpty(),
            modifier = Modifier.fillMaxWidth().heightIn(min = 52.dp),
        ) { Text("歸零全部戰鬥紀錄", color = if (ok && !a.recording) Flag.Red else Color.Unspecified) }
        if (a.recording) Hint("戰鬥紀錄中，先停止戰鬥循環才能歸零。")

        SectionTitle("魔獸 WoWCombatLog", trailing = {
            TextButton(onClick = { PanelRepository.remote("wowlog") }, enabled = ok) { Text("讀取最新") }
        })
        val wl = a.wowLog
        if (wl == null) {
            EmptyNote("在遊戲輸入 /combatlog 開啟記錄，打完一場再按「讀取最新」。")
        } else {
            WowLogDetail(wl)
        }
        if (a.hint.isNotBlank()) Hint(a.hint)
        Spacer(Modifier.height(16.dp))
    }

    if (confirmClear) {
        AlertDialog(
            onDismissRequest = { confirmClear = false },
            title = { Text("刪除全部戰鬥紀錄？") },
            text = { Text("主控台 combat_logs 裡的 ${a?.files?.size ?: 0} 筆紀錄檔會被刪除，無法復原。手機裡的戰報歷史不受影響。") },
            confirmButton = {
                TextButton(onClick = {
                    confirmClear = false
                    PanelRepository.remote("fight_clear")
                }) { Text("刪除", color = Flag.Red) }
            },
            dismissButton = { TextButton(onClick = { confirmClear = false }) { Text("取消") } },
        )
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun FightPicker(a: Analysis, ok: Boolean) {
    var open by remember { mutableStateOf(false) }
    ExposedDropdownMenuBox(expanded = open, onExpandedChange = { if (ok) open = it }) {
        OutlinedTextField(
            value = a.files.getOrElse(a.selected) { "" },
            onValueChange = {},
            readOnly = true,
            singleLine = true,
            enabled = ok,
            label = { Text("紀錄（共 ${a.files.size} 筆，新到舊）") },
            trailingIcon = { ExposedDropdownMenuDefaults.TrailingIcon(open) },
            modifier = Modifier.fillMaxWidth().menuAnchor(MenuAnchorType.PrimaryNotEditable),
        )
        ExposedDropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            a.files.forEachIndexed { i, name ->
                DropdownMenuItem(
                    text = { Text(name, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                    onClick = {
                        open = false
                        if (i != a.selected) PanelRepository.remote("fight_sel", i.toString())
                    },
                )
            }
        }
    }
}

@Composable
private fun FightDetail(r: FightReport) {
    if (r.error.isNotBlank()) {
        TextCard("這筆紀錄讀不出來：${r.error}")
        return
    }
    Surface(color = MaterialTheme.colorScheme.surfaceContainer, shape = RoundedCornerShape(16.dp)) {
        Column(Modifier.fillMaxWidth().padding(16.dp)) {
            Text(r.spec, style = MaterialTheme.typography.titleMedium)
            Spacer(Modifier.height(8.dp))
            Row(horizontalArrangement = Arrangement.spacedBy(16.dp)) {
                Stat("利用率", "${fmt1(r.utilPct)}%", Modifier.weight(1f))
                Stat("APM", fmt1(r.apm), Modifier.weight(1f))
                Stat("時長", "${fmt1(r.durationS)} 秒", Modifier.weight(1f))
            }
            Spacer(Modifier.height(8.dp))
            Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                TowerRow("送鍵", "${r.sent} 次 · 有效 ${r.effective}", MaterialTheme.colorScheme.onSurface)
                TowerRow(
                    "空轉",
                    if (r.idleGaps == 0) "沒有超過 1.8 秒" else "${r.idleGaps} 次 · 最長 ${fmt2(r.idleMaxS)} 秒",
                    if (r.idleGaps == 0) Flag.Green else Flag.Yellow,
                )
                TowerRow(
                    "回覆",
                    "成功 ${r.ackOk} · 錯誤 ${r.ackErr}",
                    if (r.ackErr == 0) MaterialTheme.colorScheme.onSurface else Flag.Yellow,
                )
            }
            if (r.keys.isNotEmpty()) {
                Spacer(Modifier.height(12.dp))
                Text("各鍵送出佔比", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                Spacer(Modifier.height(4.dp))
                val spam = r.spam.toMap()
                r.keys.forEach { k ->
                    Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.padding(vertical = 3.dp)) {
                        Text(
                            if (k.skill.isBlank()) k.key else "${k.key} ${k.skill}",
                            style = MaterialTheme.typography.bodyMedium,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                            modifier = Modifier.width(120.dp),
                        )
                        Meter(
                            (k.pct / 100.0).toFloat(),
                            if (spam.containsKey(k.key)) Flag.Yellow else MaterialTheme.colorScheme.primary,
                            modifier = Modifier.weight(1f),
                        )
                        Text(
                            "${k.count}",
                            style = MaterialTheme.typography.bodyMedium,
                            modifier = Modifier.width(48.dp).padding(start = 8.dp),
                        )
                    }
                }
                if (r.spam.isNotEmpty()) {
                    Hint("黃色：連點冗餘（${r.spam.joinToString("、") { "${it.first} ×${it.second}" }}）")
                }
            }
            if (r.damage.isNotEmpty()) {
                Spacer(Modifier.height(12.dp))
                r.damage.forEachIndexed { i, line ->
                    Text(
                        line,
                        style = if (i == 0) MaterialTheme.typography.titleSmall else MaterialTheme.typography.bodySmall,
                        color = if (i == 0) MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
            if (r.suggestions.isNotEmpty()) {
                Spacer(Modifier.height(12.dp))
                Text("建議", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                r.suggestions.forEach { Text("・$it", style = MaterialTheme.typography.bodyMedium) }
            }
        }
    }
}

@Composable
private fun WowLogDetail(w: WowLog) {
    if (w.error.isNotBlank()) {
        TextCard("讀取失敗：${w.error}")
        return
    }
    Surface(color = MaterialTheme.colorScheme.surfaceContainer, shape = RoundedCornerShape(16.dp)) {
        Column(Modifier.fillMaxWidth().padding(16.dp)) {
            Text(
                listOf(w.who, w.name).filter { it.isNotBlank() }.joinToString(" · "),
                style = MaterialTheme.typography.labelMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            Spacer(Modifier.height(8.dp))
            Row(horizontalArrangement = Arrangement.spacedBy(16.dp)) {
                Stat("DPS", compact(w.dps), Modifier.weight(1f))
                Stat("總傷", compact(w.total), Modifier.weight(1f))
                Stat("爆擊", "${fmt1(w.critPct)}%", Modifier.weight(1f))
            }
            Spacer(Modifier.height(4.dp))
            TowerRow("時長", "${fmt1(w.durationS)} 秒 · 斷法 ${w.interrupts} 次", MaterialTheme.colorScheme.onSurface)
            val top = w.spells.maxOfOrNull { it.second } ?: 0.0
            if (top > 0) {
                Spacer(Modifier.height(8.dp))
                w.spells.forEach { (name, dmg, hits) ->
                    Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.padding(vertical = 3.dp)) {
                        Text(name, style = MaterialTheme.typography.bodyMedium, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.width(120.dp))
                        Meter((dmg / top).toFloat(), MaterialTheme.colorScheme.primary, modifier = Modifier.weight(1f))
                        Text(
                            "${compact(dmg)} · $hits",
                            style = MaterialTheme.typography.bodySmall,
                            modifier = Modifier.width(84.dp).padding(start = 8.dp),
                        )
                    }
                }
            }
        }
    }
}

/** 保留筆數：離開欄位才送出 */
@Composable
private fun KeepField(value: Int, ok: Boolean, modifier: Modifier) {
    var text by remember { mutableStateOf(value.toString()) }
    var focused by remember { mutableStateOf(false) }
    LaunchedEffect(value, focused) { if (!focused) text = value.toString() }
    OutlinedTextField(
        value = text,
        onValueChange = { text = it.filter(Char::isDigit).take(3) },
        label = { Text("保留筆數", maxLines = 1) },
        singleLine = true,
        enabled = ok,
        keyboardOptions = androidx.compose.foundation.text.KeyboardOptions(
            keyboardType = androidx.compose.ui.text.input.KeyboardType.Number,
        ),
        modifier = modifier.onFocusChanged {
            if (focused && !it.isFocused) {
                val n = (text.toIntOrNull() ?: 0).coerceIn(0, 500)
                if (n != value) PanelRepository.remote("fight_keep", n.toString())
            }
            focused = it.isFocused
        },
    )
}

// ───────────────────────── 技能計算 ─────────────────────────

/** 工具 → 技能：依遊戲資料估算技能價值，一鍵套用或還原上一套 */
@Composable
fun SkillTab(now: Long) {
    val state by PanelRepository.state.collectAsStateWithLifecycle()
    val k = state.calc
    var confirm by remember { mutableStateOf<String?>(null) }

    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = 16.dp)) {
        val ok = RemoteGate(now)
        if (k == null || !k.ok) {
            if (ok) EmptyNote("主控台還沒送來技能計算；請確認主控台已選好角色設定檔。")
            return@Column
        }

        SectionTitle("技能計算")
        Text("${k.spec} · Lv.${k.level}", style = MaterialTheme.typography.titleMedium)
        if (k.priority.isNotBlank()) {
            Text("目前優先：${k.priority}", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        Spacer(Modifier.height(4.dp))
        Text(
            k.record.ifBlank { "這個專精還沒套用過計算結果。" },
            style = MaterialTheme.typography.bodySmall,
            color = Flag.Yellow,
        )

        Spacer(Modifier.height(12.dp))
        Text("平常（打小怪）用", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
        Spacer(Modifier.height(4.dp))
        SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
            k.scenarios.forEachIndexed { i, (id, label) ->
                SegmentedButton(
                    selected = k.scenario == id,
                    onClick = { if (k.scenario != id) PanelRepository.remote("calc_scen", id) },
                    enabled = ok,
                    shape = SegmentedButtonDefaults.itemShape(i, k.scenarios.size),
                ) { Text(label, maxLines = 1) }
            }
        }
        Spacer(Modifier.height(8.dp))
        StandStepper(k, ok)
        PrefSwitch(
            "用實測傷害校正權重",
            if (k.realAvailable) "用跨場分析算出的每次施放平均傷害取代遊戲資料係數" else "先到「分析」跑一次跨場分析（要有傷害結算）才能用",
            k.useReal,
            enabled = ok && k.realAvailable,
        ) { PanelRepository.remote("calc_real", if (it) "1" else "0") }

        if (k.normal.isNotEmpty()) {
            SectionTitle("建議順序")
            OrderCard("平常", k.normal)
            Spacer(Modifier.height(8.dp))
            OrderCard("王／精英", k.elite)
            if (k.desc.isNotBlank()) {
                Spacer(Modifier.height(8.dp))
                Text(k.desc, style = MaterialTheme.typography.bodyMedium)
            }
            k.changes.forEach { Text("・$it", style = MaterialTheme.typography.bodyMedium) }
        }

        if (k.rows.isNotEmpty()) {
            SectionTitle("技能價值表")
            CalcTable(k)
            Hint("權重來自遊戲資料的傷害係數（不含天賦加成）；讀條／引導技套用時會加上「移動中不放」。")
        }

        Spacer(Modifier.height(16.dp))
        Button(
            onClick = { confirm = "calc_apply" },
            enabled = ok && !k.vision,
            modifier = Modifier.fillMaxWidth().heightIn(min = 56.dp),
        ) { Text("一鍵套用（設定＋遊戲快捷列）", style = MaterialTheme.typography.titleMedium) }
        Spacer(Modifier.height(8.dp))
        OutlinedButton(
            onClick = { confirm = "calc_restore" },
            enabled = ok && !k.vision && k.hasRecord,
            modifier = Modifier.fillMaxWidth().heightIn(min = 52.dp),
        ) { Text("還原上一套") }
        if (k.vision) Hint("戰鬥循環執行中：先停止才能套用或還原。")
        if (k.status.isNotBlank()) {
            Spacer(Modifier.height(8.dp))
            TextCard(k.status)
        }
        Spacer(Modifier.height(16.dp))
    }

    confirm?.let { cmd ->
        val apply = cmd == "calc_apply"
        AlertDialog(
            onDismissRequest = { confirm = null },
            title = { Text(if (apply) "套用建議順序？" else "還原上一套？") },
            text = {
                Text(
                    if (apply) {
                        "主控台會先自動備份目前設定，再改技能順序（平常／王戰），並同步遊戲快捷列與色塊條件。套用後要在遊戲 /reload 才生效。"
                    } else {
                        "把技能順序還原成上次套用前的設定。還原後要在遊戲 /reload 才生效。"
                    }
                )
            },
            confirmButton = {
                TextButton(onClick = {
                    confirm = null
                    PanelRepository.remote(cmd)
                }) { Text(if (apply) "套用" else "還原") }
            },
            dismissButton = { TextButton(onClick = { confirm = null }) { Text("取消") } },
        )
    }
}

@Composable
private fun StandStepper(k: SkillCalc, ok: Boolean) {
    val active = k.scenario == "mobile"
    Row(verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) {
            Text("高機動時平均能站", style = MaterialTheme.typography.bodyLarge)
            Text(
                if (active) "秒就要移動" else "只在「高機動」情境使用",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        val send = { v: Double -> PanelRepository.remote("calc_stand", String.format(Locale.US, "%.1f", v.coerceIn(0.5, 10.0))) }
        FilledTonalButton(onClick = { send(k.standS - 0.5) }, enabled = ok && k.standS > 0.5) { Text("−") }
        Text(
            "${fmt1(k.standS)} 秒",
            style = MaterialTheme.typography.titleMedium,
            modifier = Modifier.padding(horizontal = 12.dp),
        )
        FilledTonalButton(onClick = { send(k.standS + 0.5) }, enabled = ok && k.standS < 10.0) { Text("+") }
    }
}

@Composable
private fun OrderCard(title: String, order: List<String>) {
    Surface(color = MaterialTheme.colorScheme.surfaceContainer, shape = RoundedCornerShape(12.dp)) {
        Column(Modifier.fillMaxWidth().padding(12.dp)) {
            Text(title, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
            Spacer(Modifier.height(4.dp))
            if (order.isEmpty()) Text("—", style = MaterialTheme.typography.bodyLarge)
            order.forEachIndexed { i, item ->
                Row(Modifier.padding(vertical = 2.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text(
                        "${i + 1}",
                        style = MaterialTheme.typography.labelMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.width(24.dp),
                    )
                    Text(item, style = MaterialTheme.typography.bodyLarge, fontWeight = FontWeight.Medium)
                }
            }
        }
    }
}

@Composable
private fun CalcTable(k: SkillCalc) {
    val cols = listOf("鍵" to 40, "技能" to 108, "施法" to 76, "冷卻" to 60, "權重" to 52, "打得完" to 60, "期望值" to 60, "備註" to 160)
    Surface(color = MaterialTheme.colorScheme.surfaceContainer, shape = RoundedCornerShape(12.dp)) {
        Column(Modifier.horizontalScroll(rememberScrollState()).padding(12.dp)) {
            Row {
                cols.forEach { (h, w) ->
                    Text(h, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.width(w.dp))
                }
            }
            k.rows.forEach { r ->
                Row(Modifier.padding(top = 6.dp)) {
                    val cells = listOf(
                        r.key, r.name, r.kind, r.cd, fmt2(r.weight), "${r.factorPct}%", trim(r.value), r.note,
                    )
                    cells.forEachIndexed { i, v ->
                        Text(
                            v,
                            style = MaterialTheme.typography.bodySmall,
                            color = if (i == 7) MaterialTheme.colorScheme.onSurfaceVariant else MaterialTheme.colorScheme.onSurface,
                            maxLines = if (i == 7) 2 else 1,
                            overflow = TextOverflow.Ellipsis,
                            modifier = Modifier.width(cols[i].second.dp).padding(end = 4.dp),
                        )
                    }
                }
            }
        }
    }
}

// ───────────────────────── 共用小元件 ─────────────────────────

@Composable
private fun Stat(label: String, value: String, modifier: Modifier = Modifier) {
    Column(modifier) {
        Text(label, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
        Text(value, style = MaterialTheme.typography.titleLarge, maxLines = 1)
    }
}

@Composable
private fun TextCard(text: String) {
    Surface(color = MaterialTheme.colorScheme.surfaceContainer, shape = RoundedCornerShape(12.dp)) {
        Text(text, style = MaterialTheme.typography.bodyMedium, modifier = Modifier.fillMaxWidth().padding(12.dp))
    }
}

@Composable
private fun Hint(text: String) {
    Text(
        text,
        style = MaterialTheme.typography.labelMedium,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        modifier = Modifier.padding(top = 4.dp),
    )
}

private fun fmt1(v: Double) = String.format(Locale.US, "%.1f", v)
private fun fmt2(v: Double) = String.format(Locale.US, "%.2f", v)
private fun trim(v: Double) = if (v == Math.floor(v)) v.toLong().toString() else String.format(Locale.US, "%.2f", v)
