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
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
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
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.esp32hud.panel.LootStats
import com.esp32hud.panel.PanelRepository
import com.esp32hud.panel.Quality
import kotlinx.coroutines.delay

@Composable
fun FishScreen(now: Long) {
    val state by PanelRepository.state.collectAsStateWithLifecycle()
    val f = state.fish
    val alive = state.linkAlive(now)
    val runMs = if (f.armed && state.fishSinceMs > 0) now - state.fishSinceMs else 0L
    val perHour = if (runMs > 60_000) f.catches * 3_600_000.0 / runMs else 0.0

    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = 16.dp)) {
        SectionTitle(if (f.armed) "自動釣魚中" else "自動釣魚未啟動")
        val awayLeft = state.control.away.remainingS(now)
        if (awayLeft >= 0 || state.control.away.enabled) {
            Text(
                listOfNotNull(
                    "離開模式開啟".takeIf { state.control.away.enabled },
                    "定時停止剩 ${mmss(awayLeft * 1000L)}".takeIf { awayLeft >= 0 },
                ).joinToString(" · "),
                style = MaterialTheme.typography.labelLarge,
                color = Flag.Yellow,
                modifier = Modifier.padding(bottom = 8.dp),
            )
        }
        Surface(color = MaterialTheme.colorScheme.surfaceContainer, shape = RoundedCornerShape(16.dp)) {
            Column(Modifier.fillMaxWidth().padding(16.dp)) {
                Row(verticalAlignment = Alignment.Bottom) {
                    Text(
                        "${f.catches}",
                        style = MaterialTheme.typography.displayMedium,
                        color = if (f.armed) Flag.Blue else MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    Text(
                        " 上鉤 / ${f.casts} 竿",
                        style = MaterialTheme.typography.titleMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.padding(bottom = 10.dp),
                    )
                }
                Spacer(Modifier.height(4.dp))
                Text(
                    f.state.ifBlank { "—" },
                    style = MaterialTheme.typography.titleMedium,
                )
                Spacer(Modifier.height(12.dp))
                Text("水花", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                Spacer(Modifier.height(4.dp))
                val over = f.level >= f.threshold
                // 白線是收竿門檻：水花超過就收竿
                Meter(
                    f.level.toFloat() / (f.threshold * 2f),
                    if (over) Flag.Green else Flag.Blue,
                    height = 20.dp,
                    marker = 0.5f,
                )
                Text(
                    "目前 ${f.level} · 峰值 ${f.peak} · 門檻 ${f.threshold}",
                    style = MaterialTheme.typography.labelMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(top = 4.dp),
                )
            }
        }

        LastCatch(state.loot)

        Spacer(Modifier.height(8.dp))
        Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
            TowerRow("本輪", if (runMs > 0) mmss(runMs) else "—", MaterialTheme.colorScheme.onSurface)
            TowerRow("每小時", if (perHour > 0) "%.1f 隻".format(perHour) else "—", Flag.Green)
            TowerRow("成功率", f.rate.ifBlank { "—" }, Flag.Yellow)
        }

        Spacer(Modifier.height(16.dp))
        FishToggleButton(now, Modifier.fillMaxWidth().heightIn(min = 56.dp))
        if (!f.armed) {
            Text(
                "開始要按兩次，避免誤觸。按下前請先讓角色面向水面，魔獸會切到最前面。",
                style = MaterialTheme.typography.labelMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(top = 4.dp),
            )
        }
        Spacer(Modifier.height(8.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            FilledTonalButton(
                onClick = { PanelRepository.fishLure() },
                enabled = alive,
                modifier = Modifier.weight(1f).heightIn(min = 52.dp),
            ) { Text("補魚餌") }
            FilledTonalButton(
                onClick = { PanelRepository.fishOpen() },
                enabled = alive,
                modifier = Modifier.weight(1f).heightIn(min = 52.dp),
            ) { Text("開箱子") }
        }

        FishRemote(now, state.control)

        LootStatsSection(now, state.loot)

        // 主控台會送最近釣到的；舊版沒有，就用手機自己記的
        val recent = state.loot?.recent.orEmpty()
        SectionTitle("最近釣到（${recent.size.coerceAtLeast(state.fishLoot.size)}）")
        if (recent.isNotEmpty()) {
            Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                recent.forEach { LootRow(it.name, listOfNotNull(it.quality?.takeIf { q -> q != Quality.COMMON }?.word, it.at).joinToString("　"), it.quality) }
            }
        } else if (state.fishLoot.isEmpty()) {
            EmptyNote("釣到的物品會依序列在這裡，最多保留 30 筆。")
        } else {
            Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                state.fishLoot.forEach { TowerRow("", it, MaterialTheme.colorScheme.onSurface) }
            }
        }
        Spacer(Modifier.height(16.dp))
    }
}

/**
 * 開始／停止釣魚（釣魚頁與全螢幕搖桿共用）。
 * 開始要在 3 秒內按第二次才送出，停止按一次就停。
 */
@Composable
internal fun FishToggleButton(now: Long, modifier: Modifier = Modifier) {
    val state by PanelRepository.state.collectAsStateWithLifecycle()
    val fishing = state.fish.armed
    val alive = state.linkAlive(now)
    var confirm by remember { mutableStateOf(false) }
    LaunchedEffect(confirm, fishing) {
        if (confirm) {
            if (!fishing) delay(3_000)
            confirm = false
        }
    }
    Button(
        onClick = {
            when {
                fishing -> PanelRepository.fishStop()
                !confirm -> confirm = true
                else -> {
                    confirm = false
                    PanelRepository.remote("fishstart")
                }
            }
        },
        enabled = alive && (fishing || (state.control.known && state.control.allowed)),
        modifier = modifier,
        colors = when {
            fishing -> ButtonDefaults.buttonColors(containerColor = Flag.Red, contentColor = Color.White)
            confirm -> ButtonDefaults.buttonColors(containerColor = Flag.Yellow, contentColor = Color.Black)
            else -> ButtonDefaults.buttonColors(containerColor = Flag.Green, contentColor = Color.Black)
        },
    ) {
        Text(
            when {
                fishing -> "停止釣魚"
                confirm -> "再按一次開始"
                else -> "開始釣魚"
            },
            style = MaterialTheme.typography.titleMedium,
            maxLines = 1,
        )
    }
}

/** 剛釣到什麼：一眼看得到的大字 */
@Composable
private fun LastCatch(loot: LootStats?) {
    val last = loot?.recent?.firstOrNull() ?: return
    Spacer(Modifier.height(8.dp))
    Surface(color = MaterialTheme.colorScheme.surfaceContainer, shape = RoundedCornerShape(16.dp)) {
        Column(Modifier.fillMaxWidth().padding(16.dp)) {
            Text(
                listOfNotNull("剛釣到", last.at, last.quality?.word).joinToString("　"),
                style = MaterialTheme.typography.labelMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            Text(last.name, style = MaterialTheme.typography.headlineMedium, color = last.quality?.ink ?: MaterialTheme.colorScheme.onSurface)
            Text(
                "這次共 ${loot.total} 個、${loot.kinds} 種",
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(top = 4.dp),
            )
        }
    }
}

/** 物品一列：名稱用品質的顏色，品質也寫成字 */
@Composable
private fun LootRow(name: String, text: String, quality: Quality?) {
    Surface(color = MaterialTheme.colorScheme.surfaceContainer) {
        Row(Modifier.fillMaxWidth().heightIn(min = 44.dp).padding(horizontal = 12.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(name, style = MaterialTheme.typography.titleMedium, color = quality?.ink ?: MaterialTheme.colorScheme.onSurface, modifier = Modifier.weight(1f))
            Text(text, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(start = 12.dp))
        }
    }
}

/** 主控台的拾取統計：依數量排序，可清空 */
@Composable
private fun LootStatsSection(now: Long, loot: LootStats?) {
    var confirm by remember { mutableStateOf(false) }
    val full by PanelRepository.state.collectAsStateWithLifecycle()
    // 遙控條件同 RemoteGate，但不重複顯示提示（上面的釣魚工具已經顯示過）
    val ok = full.linkAlive(now) && full.control.known && full.control.allowed
    if (loot == null) return
    SectionTitle("拾取統計（共 ${loot.total} 件 · ${loot.kinds} 種）")
    Text(
        when (loot.source) {
            "chat" -> "來源：遊戲聊天紀錄，會晚幾分鐘"
            "strip" -> "開著主控台到現在釣到的"
            else -> "等待主控台資料"
        },
        style = MaterialTheme.typography.labelMedium,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        modifier = Modifier.padding(bottom = 4.dp),
    )
    if (loot.items.isEmpty()) {
        EmptyNote("還沒有釣到。開始釣魚後會自動累計。")
    } else {
        Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
            loot.items.forEach { (name, n, quality) ->
                val pct = if (loot.total > 0) n * 100.0 / loot.total else 0.0
                LootRow(name, "$n 個　${"%.0f".format(pct)}%", quality)
            }
        }
    }
    Spacer(Modifier.height(8.dp))
    OutlinedButton(
        onClick = { confirm = true },
        enabled = ok && loot.total > 0,
        modifier = Modifier.fillMaxWidth().heightIn(min = 52.dp),
    ) { Text("清空拾取統計") }
    if (confirm) {
        AlertDialog(
            onDismissRequest = { confirm = false },
            title = { Text("清空拾取統計？") },
            text = { Text("只清主控台畫面上的累計，已寫入的拾取 CSV 不會刪。") },
            confirmButton = {
                TextButton(onClick = {
                    confirm = false
                    PanelRepository.remote("loot_clear")
                }) { Text("清空", color = Flag.Red) }
            },
            dismissButton = { TextButton(onClick = { confirm = false }) { Text("取消") } },
        )
    }
}
