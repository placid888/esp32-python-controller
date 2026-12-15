package com.esp32hud.panel.ui

import androidx.compose.foundation.clickable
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
fun TacticsTab(now: Long) {
    val state by PanelRepository.state.collectAsStateWithLifecycle()
    val tac = state.tactics
    var editKey by remember { mutableStateOf<TacGuard?>(null) }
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
                        if (tac.combatRunning) "\n戰鬥循環執行中：停止後重新啟動才會生效。" else "",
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
            SectionTitle("條件式插隊", Modifier.padding(horizontal = 16.dp))
            Text(
                tac.boost.removePrefix("條件式插隊：") + "（規則要在主控台設定）",
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(horizontal = 16.dp),
            )
        }
        Spacer(Modifier.height(24.dp))
    }

    editKey?.let { g ->
        KeyDialog(g, onDismiss = { editKey = null }) { key ->
            editKey = null
            if (key != g.key) send(JSONObject().put("g", g.id).put("key", key))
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

@Composable
private fun KeyDialog(g: TacGuard, onDismiss: () -> Unit, onSave: (String) -> Unit) {
    var key by remember(g.id) { mutableStateOf(g.key) }
    val ok = key.isNotBlank() && key.length <= 24
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("${g.label}按鍵") },
        text = {
            Column {
                Text("ESP32 要按的鍵，遊戲快捷列要綁同一個鍵。例如 5、shift+5、f4。", style = MaterialTheme.typography.bodyMedium)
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

/** 把第 from 項移到 to（超出範圍就不動） */
internal fun <T> List<T>.moved(from: Int, to: Int): List<T> {
    if (from !in indices || to !in indices || from == to) return this
    val m = toMutableList()
    m.add(to, m.removeAt(from))
    return m
}
