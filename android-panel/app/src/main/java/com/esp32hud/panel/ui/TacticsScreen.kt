package com.esp32hud.panel.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Slider
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import com.esp32hud.panel.TacBoost
import com.esp32hud.panel.TacParty
import kotlin.math.roundToInt
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.KeyboardArrowDown
import androidx.compose.material.icons.outlined.KeyboardArrowUp
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.esp32hud.panel.PanelRepository
import com.esp32hud.panel.TacGuard
import com.esp32hud.panel.Tactics
import org.json.JSONObject

/** 關掉會讓送鍵少一道保護的項目，要先確認 */
private val SAFETY_IDS = setOf("hb", "id", "cast")

private fun send(o: JSONObject) = PanelRepository.remote("tac_set", o.toString())

@Composable
fun TacticsTab(now: Long, onPick: (String) -> Unit) {
    val state by PanelRepository.state.collectAsStateWithLifecycle()
    val tac = state.tactics
    var editKey by remember { mutableStateOf<TacGuard?>(null) }
    var textEdit by remember { mutableStateOf<TextEdit?>(null) }
    var confirmOff by remember { mutableStateOf<TacGuard?>(null) }

    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState())) {
        Column(Modifier.padding(horizontal = 16.dp)) {
            val ok = RemoteGate(now)
            if (tac == null) {
                Text(
                    if (ok) "等待主控台傳來戰術設定…（主控台需要更新到含「戰術」的版本）" else "",
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(top = 16.dp),
                )
            } else {
                Text(tac.spec, style = MaterialTheme.typography.titleMedium, modifier = Modifier.padding(top = 16.dp))
                Text(
                    "改動會直接存進設定檔（自動備份）。" +
                        if (tac.combatRunning) "\n戰鬥循環執行中：存檔後會用新設定立刻重新套用。" else "",
                    style = MaterialTheme.typography.labelMedium,
                    color = if (tac.combatRunning) Flag.Yellow else MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(top = 4.dp),
                )
            }
        }
        if (tac != null) {
            GuardList(tac, onKey = { editKey = it }) { g, on ->
                if (!on && g.id in SAFETY_IDS) confirmOff = g
                else send(JSONObject().put("g", g.id).put("en", on))
            }
            OrderEditor("技能順序", "由上往下，越上面越優先。", tac.order, tac.keys, "sp")
            AoeWhitelist(tac)
            OrderEditor("王戰順序", "「王戰順序」開啟且偵測到王的血量條時改用這組。", tac.bossOrder, tac.keys, "bsp")
            tac.party?.let { PartySection(it, onPick) { e -> textEdit = e } }
            BoostSection(tac, onPick)
        }
        Spacer(Modifier.height(24.dp))
    }

    editKey?.let { g ->
        KeyDialog("${g.label}按鍵", g.key, allowEmpty = false, onDismiss = { editKey = null }) { key ->
            editKey = null
            if (key != g.key) send(JSONObject().put("g", g.id).put("key", key))
        }
    }
    textEdit?.let { e ->
        KeyDialog(e.title, e.current, e.allowEmpty, e.hint, onDismiss = { textEdit = null }) { v ->
            textEdit = null
            if (v != e.current) e.onSave(v)
        }
    }
    confirmOff?.let { g ->
        AlertDialog(
            onDismissRequest = { confirmOff = null },
            title = { Text("關閉${g.label}？") },
            text = { Text("${g.desc}。關閉後少一道保護，遊戲畫面異常時可能照樣送鍵。") },
            confirmButton = {
                TextButton(onClick = {
                    confirmOff = null
                    send(JSONObject().put("g", g.id).put("en", false))
                }) { Text("關閉") }
            },
            dismissButton = { TextButton(onClick = { confirmOff = null }) { Text("取消") } },
        )
    }
}

@Composable
private fun GuardList(tac: Tactics, onKey: (TacGuard) -> Unit, onToggle: (TacGuard, Boolean) -> Unit) {
    val groups = listOf(
        "安全防護" to tac.guards.filter { it.id in SAFETY_IDS },
        "戰鬥輔助" to tac.guards.filter { it.id !in SAFETY_IDS },
    )
    for ((title, list) in groups) {
        if (list.isEmpty()) continue
        SectionTitle(title, Modifier.padding(horizontal = 16.dp))
        list.forEachIndexed { i, g ->
            if (i > 0) HorizontalDivider(Modifier.padding(start = 16.dp))
            val warn = !g.enabled && g.id in SAFETY_IDS
            ListItem(
                headlineContent = { Text(g.label) },
                supportingContent = {
                    Text(
                        if (g.hasKey) "${g.desc}\n按鍵：${g.key.ifBlank { "未設定" }}（點一下修改）" else g.desc,
                        color = if (warn) Flag.Yellow else MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                },
                trailingContent = { Switch(checked = g.enabled, onCheckedChange = { onToggle(g, it) }) },
                colors = ListItemDefaults.colors(containerColor = Color.Transparent),
                modifier = if (g.hasKey) Modifier.clickable { onKey(g) } else Modifier,
            )
        }
    }
}

@Composable
private fun OrderEditor(title: String, hint: String, saved: List<String>, keys: Map<String, String>, field: String) {
    var list by remember(saved) { mutableStateOf(saved) }
    val dirty = list != saved
    SectionTitle(title, Modifier.padding(horizontal = 16.dp))
    Text(
        hint,
        style = MaterialTheme.typography.labelMedium,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        modifier = Modifier.padding(horizontal = 16.dp),
    )
    list.forEachIndexed { i, slot ->
        Row(
            Modifier.fillMaxWidth().padding(start = 16.dp, end = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                "${i + 1}",
                style = MaterialTheme.typography.labelLarge,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.width(28.dp),
            )
            Text("技能 $slot", style = MaterialTheme.typography.bodyLarge, modifier = Modifier.weight(1f))
            Text(
                keys[slot]?.let { shortKey(it) } ?: "",
                style = MaterialTheme.typography.labelLarge,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(end = 8.dp),
            )
            IconButton(onClick = { list = list.moved(i, i - 1) }, enabled = i > 0) {
                Icon(Icons.Outlined.KeyboardArrowUp, contentDescription = "技能 $slot 往前")
            }
            IconButton(onClick = { list = list.moved(i, i + 1) }, enabled = i < list.lastIndex) {
                Icon(Icons.Outlined.KeyboardArrowDown, contentDescription = "技能 $slot 往後")
            }
        }
    }
    if (dirty) {
        Row(Modifier.padding(horizontal = 16.dp, vertical = 8.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Button(onClick = { send(JSONObject().put(field, list.joinToString(","))) }) { Text("儲存$title") }
            OutlinedButton(onClick = { list = saved }) { Text("還原") }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun AoeWhitelist(tac: Tactics) {
    var picked by remember(tac.aoe) { mutableStateOf(tac.aoe.toSet()) }
    val dirty = picked != tac.aoe.toSet()
    SectionTitle("AoE 白名單", Modifier.padding(horizontal = 16.dp))
    Text(
        if (picked.isEmpty()) "目前不限技能：AoE 模式照技能順序全部都按。" else "AoE 模式只按勾選的技能，順序跟上面的技能順序一樣。",
        style = MaterialTheme.typography.labelMedium,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        modifier = Modifier.padding(horizontal = 16.dp),
    )
    FlowRow(
        Modifier.padding(horizontal = 16.dp, vertical = 4.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        for (slot in tac.order) {
            FilterChip(
                selected = slot in picked,
                onClick = { picked = if (slot in picked) picked - slot else picked + slot },
                label = { Text(slot) },
            )
        }
    }
    if (dirty) {
        Row(Modifier.padding(horizontal = 16.dp, vertical = 4.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Button(onClick = {
                send(JSONObject().put("aoe", tac.order.filter { it in picked }.joinToString(",")))
            }) { Text("儲存白名單") }
            OutlinedButton(onClick = { picked = tac.aoe.toSet() }) { Text("還原") }
        }
    }
}

/** 文字輸入對話框要用的資料 */
private class TextEdit(
    val title: String,
    val current: String,
    val allowEmpty: Boolean,
    val hint: String,
    val onSave: (String) -> Unit,
)

@Composable
private fun KeyDialog(
    title: String,
    current: String,
    allowEmpty: Boolean,
    hint: String = "ESP32 要按的鍵，遊戲快捷列要綁同一個鍵。例如 5、shift+5、f4。",
    onDismiss: () -> Unit,
    onSave: (String) -> Unit,
) {
    var key by remember(title) { mutableStateOf(current) }
    val ok = (allowEmpty || key.isNotBlank()) && key.length <= 40
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(title) },
        text = {
            Column {
                Text(hint, style = MaterialTheme.typography.bodyMedium)
                OutlinedTextField(
                    value = key,
                    onValueChange = { key = it.trim().lowercase() },
                    singleLine = true,
                    isError = !ok,
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Ascii),
                    modifier = Modifier.fillMaxWidth().padding(top = 12.dp),
                )
            }
        },
        confirmButton = { TextButton(onClick = { onSave(key) }, enabled = ok) { Text("儲存") } },
        dismissButton = { TextButton(onClick = onDismiss) { Text("取消") } },
    )
}

private fun sendParty(o: JSONObject) = PanelRepository.remote("party_set", o.toString())

private fun sendBoost(o: JSONObject) = PanelRepository.remote("boost_set", o.toString())

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun PartySection(p: TacParty, onPick: (String) -> Unit, onText: (TextEdit) -> Unit) {
    SectionTitle("小隊補師", Modifier.padding(horizontal = 16.dp))
    ListItem(
        headlineContent = { Text("小隊補師") },
        supportingContent = {
            Text("5 人副本掃小隊血量，先選隊友再按補血鍵", color = MaterialTheme.colorScheme.onSurfaceVariant)
        },
        trailingContent = {
            Switch(checked = p.enabled, onCheckedChange = { sendParty(JSONObject().put("en", it)) })
        },
        colors = ListItemDefaults.colors(containerColor = Color.Transparent),
    )
    if (!p.roiOk) {
        Row(
            Modifier.padding(horizontal = 16.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                "小隊框架範圍還沒校正，補師看不到血量。",
                style = MaterialTheme.typography.labelMedium,
                color = Flag.Yellow,
                modifier = Modifier.weight(1f),
            )
            TextButton(onClick = { onPick("party_tl") }) { Text("去畫面抓") }
        }
    }
    Label("策略")
    FlowRow(Modifier.padding(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        for ((id, label) in p.strategies) {
            FilterChip(
                selected = p.strategy == id,
                onClick = { if (p.strategy != id) sendParty(JSONObject().put("strategy", id)) },
                label = { Text(label) },
            )
        }
    }
    Label("支援對象")
    FlowRow(Modifier.padding(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        for (slot in 0..5) {
            FilterChip(
                selected = p.slot == slot,
                onClick = { if (p.slot != slot) sendParty(JSONObject().put("slot", slot)) },
                label = { Text(if (slot == 0) "自動（最低血量）" else "第 $slot 格") },
            )
        }
    }
    for ((id, label, key) in p.keys) {
        val optional = id == "assist"
        ListItem(
            headlineContent = { Text("${label}鍵") },
            supportingContent = { Text(key.ifBlank { if (optional) "不用" else "未設定" }, color = MaterialTheme.colorScheme.onSurfaceVariant) },
            colors = ListItemDefaults.colors(containerColor = Color.Transparent),
            modifier = Modifier.clickable {
                onText(
                    TextEdit(
                        "${label}鍵",
                        key,
                        allowEmpty = optional,
                        hint = if (optional) "補完血、戰鬥中沒有敵對目標時按這個鍵切回主坦目標（例如 /assist 巨集）。留空＝不用。"
                        else "ESP32 要按的鍵，遊戲快捷列要綁同一個鍵。不能跟選隊友鍵重複。",
                    ) { sendParty(JSONObject().put("key", id).put("v", it)) },
                )
            },
        )
    }
    ListItem(
        headlineContent = { Text("選隊友鍵（第 1～5 格）") },
        supportingContent = { Text(p.targetKeys.joinToString("  "), color = MaterialTheme.colorScheme.onSurfaceVariant) },
        colors = ListItemDefaults.colors(containerColor = Color.Transparent),
        modifier = Modifier.clickable {
            onText(
                TextEdit(
                    "選隊友鍵",
                    p.targetKeys.joinToString(","),
                    allowEmpty = false,
                    hint = "5 個按鍵用逗號分開，依小隊第 1～5 格的順序，例如 f1,f2,f3,f4,f5。",
                ) { sendParty(JSONObject().put("tk", it)) },
            )
        },
    )
    HealLines(p)
}

@Composable
private fun HealLines(p: TacParty) {
    var pct by remember(p.pct) { mutableStateOf(p.pct) }
    var min by remember(p.minCount) { mutableIntStateOf(p.minCount) }
    val names = listOf("緊急大補", "常規單補", "群補")
    Label("血線（隊友血量低於這個百分比就出手）")
    names.forEachIndexed { i, name ->
        SliderRow("$name ${pct[i]}%", pct[i].toFloat(), 5f..100f, 18) { v ->
            pct = pct.toMutableList().also { it[i] = (v / 5).roundToInt() * 5 }
        }
    }
    SliderRow("群補人數 $min 人以上", min.toFloat(), 2f..5f, 2) { min = it.roundToInt() }
    val bad = pct[0] > pct[1]
    if (bad) {
        Text(
            "緊急血線不能高於常規血線",
            style = MaterialTheme.typography.labelMedium,
            color = Flag.Red,
            modifier = Modifier.padding(horizontal = 16.dp),
        )
    }
    if (pct != p.pct || min != p.minCount) {
        Row(Modifier.padding(horizontal = 16.dp, vertical = 4.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Button(
                enabled = !bad,
                onClick = {
                    // 一次送出：只存一次檔、戰鬥中只重新套用一次
                    sendParty(JSONObject().put("pcts", org.json.JSONArray(pct)).put("min", min))
                },
            ) { Text("儲存血線") }
            OutlinedButton(onClick = {
                pct = p.pct
                min = p.minCount
            }) { Text("還原") }
        }
    }
}

@Composable
private fun SliderRow(label: String, value: Float, range: ClosedFloatingPointRange<Float>, steps: Int, onChange: (Float) -> Unit) {
    Column(Modifier.padding(horizontal = 16.dp)) {
        Text(label, style = MaterialTheme.typography.bodyMedium)
        Slider(value = value, onValueChange = onChange, valueRange = range, steps = steps)
    }
}

@Composable
private fun Label(text: String) {
    Text(
        text,
        style = MaterialTheme.typography.labelMedium,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        modifier = Modifier.padding(start = 16.dp, end = 16.dp, top = 12.dp, bottom = 4.dp),
    )
}

@Composable
private fun BoostSection(tac: Tactics, onPick: (String) -> Unit) {
    var editing by remember { mutableStateOf<Int?>(null) }
    SectionTitle("條件式插隊", Modifier.padding(horizontal = 16.dp))
    Text(
        "畫面上某個色塊亮起時（例如觸發效果圖示），把指定技能插到前面。越上面的規則越優先，最多 5 條。",
        style = MaterialTheme.typography.labelMedium,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        modifier = Modifier.padding(horizontal = 16.dp),
    )
    tac.boosts.forEachIndexed { i, b ->
        if (i > 0) HorizontalDivider(Modifier.padding(start = 72.dp))
        ListItem(
            leadingContent = {
                Box(
                    Modifier.size(40.dp)
                        .background(Color(b.r, b.g, b.b), RoundedCornerShape(8.dp))
                        .border(1.dp, MaterialTheme.colorScheme.outline, RoundedCornerShape(8.dp)),
                )
            },
            headlineContent = { Text("${i + 1}. ${b.label.ifBlank { "技能 ${b.skill}" }}") },
            supportingContent = {
                Text(
                    "亮起時技能 ${b.skill} 排到${if (b.before.isBlank()) "最前面" else "技能 ${b.before} 前面"} · (${b.x}, ${b.y}) ±${b.tolerance}",
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            },
            trailingContent = {
                Switch(checked = b.enabled, onCheckedChange = {
                    sendBoost(JSONObject().put("op", "toggle").put("i", i).put("en", it))
                })
            },
            colors = ListItemDefaults.colors(containerColor = Color.Transparent),
            modifier = Modifier.clickable { editing = i },
        )
    }
    if (tac.boosts.size < 5) {
        OutlinedButton(
            onClick = { editing = -1 },
            modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
        ) { Text("新增插隊規則") }
    }
    editing?.let { i ->
        BoostDialog(
            index = i,
            rule = tac.boosts.getOrNull(i),
            slots = tac.order,
            onDismiss = { editing = null },
            onPick = {
                editing = null
                onPick("boost:$i")
            },
        )
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun BoostDialog(index: Int, rule: TacBoost?, slots: List<String>, onDismiss: () -> Unit, onPick: () -> Unit) {
    val isNew = rule == null
    var skill by remember { mutableStateOf(rule?.skill ?: "") }
    var before by remember { mutableStateOf(rule?.before ?: "") }
    var label by remember { mutableStateOf(rule?.label ?: "") }
    var tol by remember { mutableFloatStateOf((rule?.tolerance ?: 40).toFloat()) }
    var base by remember { mutableStateOf(rule?.requireBase ?: true) }
    var confirmDel by remember { mutableStateOf(false) }
    val ok = skill.isNotBlank() && skill != before
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(if (isNew) "新增插隊規則" else "插隊規則 ${index + 1}") },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState())) {
                if (isNew) {
                    Text(
                        "存好後到「畫面」分頁點那個色塊，選「插隊 N」寫入位置和顏色。",
                        style = MaterialTheme.typography.labelMedium,
                        color = Flag.Yellow,
                        modifier = Modifier.padding(bottom = 8.dp),
                    )
                } else {
                    Row(Modifier.padding(bottom = 12.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        OutlinedButton(onClick = onPick) { Text("抓色塊") }
                        if (index > 0) {
                            OutlinedButton(onClick = {
                                sendBoost(JSONObject().put("op", "up").put("i", index))
                                onDismiss()
                            }) { Text("往前") }
                        }
                        OutlinedButton(onClick = { confirmDel = true }) { Text("刪除", color = Flag.Red) }
                    }
                }
                Text("插隊的技能", style = MaterialTheme.typography.labelMedium)
                FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    for (s in slots) FilterChip(selected = skill == s, onClick = { skill = s }, label = { Text(s) })
                }
                Text("排到", style = MaterialTheme.typography.labelMedium, modifier = Modifier.padding(top = 8.dp))
                FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    FilterChip(selected = before.isBlank(), onClick = { before = "" }, label = { Text("最前面") })
                    for (s in slots) {
                        if (s != skill) FilterChip(selected = before == s, onClick = { before = s }, label = { Text("$s 前") })
                    }
                }
                OutlinedTextField(
                    value = label,
                    onValueChange = { label = it.take(16) },
                    singleLine = true,
                    label = { Text("名稱（可留空）") },
                    modifier = Modifier.fillMaxWidth().padding(top = 8.dp),
                )
                Text("顏色容差 ${tol.roundToInt()}", style = MaterialTheme.typography.labelMedium, modifier = Modifier.padding(top = 8.dp))
                Slider(value = tol, onValueChange = { tol = it }, valueRange = 0f..120f)
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text("技能本身也要可以用才插隊", style = MaterialTheme.typography.bodyMedium, modifier = Modifier.weight(1f))
                    Switch(checked = base, onCheckedChange = { base = it })
                }
            }
        },
        confirmButton = {
            TextButton(enabled = ok, onClick = {
                sendBoost(
                    JSONObject().put("op", "put").put("i", if (isNew) -1 else index)
                        .put("skill", skill).put("before", before).put("label", label.trim())
                        .put("tol", tol.roundToInt()).put("base", base),
                )
                onDismiss()
            }) { Text("儲存") }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text("取消") } },
    )
    if (confirmDel) {
        AlertDialog(
            onDismissRequest = { confirmDel = false },
            title = { Text("刪除插隊規則 ${index + 1}？") },
            confirmButton = {
                TextButton(onClick = {
                    sendBoost(JSONObject().put("op", "del").put("i", index))
                    confirmDel = false
                    onDismiss()
                }) { Text("刪除") }
            },
            dismissButton = { TextButton(onClick = { confirmDel = false }) { Text("取消") } },
        )
    }
}

/** 把第 from 項移到 to（超出範圍就不動） */
internal fun <T> List<T>.moved(from: Int, to: Int): List<T> {
    if (from !in indices || to !in indices || from == to) return this
    val m = toMutableList()
    m.add(to, m.removeAt(from))
    return m
}
