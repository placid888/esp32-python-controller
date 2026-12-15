package com.esp32hud.panel.ui

import androidx.compose.foundation.clickable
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
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import kotlinx.coroutines.launch
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.esp32hud.panel.PanelRepository
import com.esp32hud.panel.Report
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

@Composable
fun ReportScreen(wide: Boolean) {
    val history by PanelRepository.history.collectAsStateWithLifecycle()
    var selectedAt by rememberSaveable { mutableStateOf<Long?>(null) }
    var confirmClear by remember { mutableStateOf(false) }

    val ordered = history.asReversed()
    val selected = ordered.firstOrNull { it.atMs == selectedAt } ?: ordered.firstOrNull()
    val withDps = history.filter { it.full && it.dps > 0 }
    val best = withDps.maxByOrNull { it.dps }

    if (history.isEmpty()) {
        Column(Modifier.fillMaxSize().padding(16.dp)) {
            SectionTitle("戰報")
            EmptyNote("每場戰鬥結束後，主控台送來的結算會自動存在手機裡（最多 200 場），包含全部技能的傷害與次數。")
        }
        return
    }

    val detail: @Composable (Modifier) -> Unit = { m ->
        LazyColumn(m.padding(horizontal = 16.dp)) {
            item { Trend(withDps, best) }
            if (selected != null) item { Detail(selected, best) }
            item { Spacer(Modifier.height(16.dp)) }
        }
    }
    val list: @Composable (Modifier) -> Unit = { m ->
        LazyColumn(m.padding(horizontal = 16.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            item {
                SectionTitle("歷史 ${history.size} 場", trailing = {
                    TextButton(onClick = { confirmClear = true }) { Text("清除全部") }
                })
            }
            items(ordered, key = { it.atMs }) { r ->
                HistoryRow(r, r === selected, best != null && r.atMs == best.atMs) { selectedAt = r.atMs }
            }
            item { Spacer(Modifier.height(16.dp)) }
        }
    }

    if (wide) {
        Row(Modifier.fillMaxSize()) {
            detail(Modifier.weight(1.2f))
            list(Modifier.weight(1f))
        }
    } else {
        // 直向：同一條捲動，趨勢 → 選中的那場 → 歷史清單；點清單回到頂端看細節
        val listState = rememberLazyListState()
        val scope = rememberCoroutineScope()
        LazyColumn(Modifier.fillMaxSize().padding(horizontal = 16.dp), state = listState) {
            item { Trend(withDps, best) }
            if (selected != null) item { Detail(selected, best) }
            item {
                SectionTitle("歷史 ${history.size} 場", trailing = {
                    TextButton(onClick = { confirmClear = true }) { Text("清除全部") }
                })
            }
            items(ordered, key = { it.atMs }) { r ->
                HistoryRow(r, r === selected, best != null && r.atMs == best.atMs) {
                    selectedAt = r.atMs
                    scope.launch { listState.animateScrollToItem(1) }
                }
            }
            item { Spacer(Modifier.height(16.dp)) }
        }
    }

    if (confirmClear) {
        AlertDialog(
            onDismissRequest = { confirmClear = false },
            title = { Text("清除全部戰報？") },
            text = { Text("${history.size} 場紀錄會從手機刪除，無法復原。") },
            confirmButton = {
                TextButton(onClick = { PanelRepository.deleteHistory(); confirmClear = false }) { Text("清除") }
            },
            dismissButton = { TextButton(onClick = { confirmClear = false }) { Text("取消") } },
        )
    }
}

private val timeFmt = SimpleDateFormat("M/d HH:mm", Locale.TAIWAN)

@Composable
private fun Trend(withDps: List<Report>, best: Report?) {
    SectionTitle("秒傷趨勢")
    if (withDps.size < 2) {
        EmptyNote("累積兩場以上就會畫出秒傷趨勢；紫點是個人最佳。")
        return
    }
    val recent = withDps.takeLast(40)
    val bestIdx = recent.indexOfFirst { it.atMs == best?.atMs }.takeIf { it >= 0 }
    Surface(color = MaterialTheme.colorScheme.surfaceContainer, shape = RoundedCornerShape(12.dp)) {
        Column(Modifier.fillMaxWidth().padding(12.dp)) {
            LineChart(recent.map { it.dps.toFloat() }, Flag.Green, Modifier.fillMaxWidth().height(120.dp), best = bestIdx)
            Spacer(Modifier.height(6.dp))
            Text(
                "最近 ${recent.size} 場 · 平均 ${compact(recent.map { it.dps }.average())} · 最佳 ${compact(best?.dps ?: 0.0)}",
                style = MaterialTheme.typography.labelMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}

@Composable
private fun Detail(r: Report, best: Report?) {
    SectionTitle(timeFmt.format(Date(r.atMs)))
    if (r.full) {
        val isBest = best != null && best.atMs == r.atMs
        Row(verticalAlignment = Alignment.Bottom) {
            Text(
                compact(r.dps),
                style = MaterialTheme.typography.displayMedium,
                color = if (isBest) Flag.Purple else MaterialTheme.colorScheme.onSurface,
            )
            Spacer(Modifier.width(8.dp))
            Text(
                if (isBest) "秒傷 · 個人最佳" else "秒傷",
                style = MaterialTheme.typography.titleMedium,
                color = if (isBest) Flag.Purple else MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(bottom = 10.dp),
            )
        }
        Spacer(Modifier.height(8.dp))
        Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
            TowerRow("總傷害", compact(r.total), MaterialTheme.colorScheme.onSurface)
            TowerRow("爆擊率", "%.1f%%".format(r.critPct), Flag.Yellow)
            TowerRow("斷法", "${r.interrupts} 次", Flag.Blue)
            TowerRow("未命中", "${r.misses} 次", MaterialTheme.colorScheme.onSurfaceVariant)
            TowerRow("閃／招／格", "${r.dodge} / ${r.parry} / ${r.block}", MaterialTheme.colorScheme.onSurfaceVariant)
        }
    } else if (r.slots.isNotEmpty()) {
        Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
            r.slots.forEach { TowerRow("", it, MaterialTheme.colorScheme.onSurface) }
        }
    }
    SectionTitle("技能傷害（${r.spells.size}）")
    val max = r.spells.maxOfOrNull { it.damage }?.takeIf { it > 0 } ?: 1.0
    val total = r.spells.sumOf { it.damage }.takeIf { it > 0 } ?: 1.0
    Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
        r.spells.forEach { sp ->
            Column {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(
                        sp.name,
                        style = MaterialTheme.typography.titleSmall,
                        modifier = Modifier.weight(1f),
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                    val right = if (r.full) {
                        "${compact(sp.damage)} · ${"%.0f".format(sp.damage / total * 100)}% · ${sp.casts} 次"
                    } else {
                        "${sp.damage.toInt()}%"
                    }
                    Text(right, style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                Spacer(Modifier.height(4.dp))
                Meter((sp.damage / max).toFloat(), Flag.Blue)
            }
        }
    }
}

@Composable
private fun HistoryRow(r: Report, selected: Boolean, isBest: Boolean, onClick: () -> Unit) {
    Row(
        Modifier
            .fillMaxWidth()
            .heightIn(min = 52.dp)
            .clickable(onClick = onClick)
            .padding(horizontal = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            timeFmt.format(Date(r.atMs)),
            style = MaterialTheme.typography.bodyMedium,
            color = if (selected) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.width(96.dp),
        )
        Text(
            if (r.full) compact(r.dps) else r.slots.firstOrNull() ?: "—",
            style = MaterialTheme.typography.titleMedium,
            color = if (isBest) Flag.Purple else MaterialTheme.colorScheme.onSurface,
            modifier = Modifier.weight(1f),
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
        Text(
            r.spells.firstOrNull()?.name ?: "",
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.width(96.dp),
        )
    }
}
