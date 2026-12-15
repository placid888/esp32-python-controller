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
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.esp32hud.panel.PanelRepository

@Composable
fun FishScreen(now: Long) {
    val state by PanelRepository.state.collectAsStateWithLifecycle()
    val f = state.fish
    val alive = state.linkAlive(now)
    val runMs = if (f.armed && state.fishSinceMs > 0) now - state.fishSinceMs else 0L
    val perHour = if (runMs > 60_000) f.catches * 3_600_000.0 / runMs else 0.0

    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = 16.dp)) {
        SectionTitle(if (f.armed) "自動釣魚中" else "自動釣魚未啟動")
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

        Spacer(Modifier.height(8.dp))
        Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
            TowerRow("本輪", if (runMs > 0) mmss(runMs) else "—", MaterialTheme.colorScheme.onSurface)
            TowerRow("每小時", if (perHour > 0) "%.1f 隻".format(perHour) else "—", Flag.Green)
            TowerRow("成功率", f.rate.ifBlank { "—" }, Flag.Yellow)
        }

        Spacer(Modifier.height(16.dp))
        Button(
            onClick = { PanelRepository.fishStop() },
            enabled = alive && f.armed,
            modifier = Modifier.fillMaxWidth().heightIn(min = 56.dp),
            colors = ButtonDefaults.buttonColors(containerColor = Flag.Red, contentColor = Color.White),
        ) { Text("停止釣魚", style = MaterialTheme.typography.titleMedium) }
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

        SectionTitle("拾取紀錄（${state.fishLoot.size}）")
        if (state.fishLoot.isEmpty()) {
            EmptyNote("上鉤後撿到的物品會依序列在這裡，最多保留 30 筆。")
        } else {
            Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                state.fishLoot.forEach { TowerRow("", it, MaterialTheme.colorScheme.onSurface) }
            }
        }
        Spacer(Modifier.height(16.dp))
    }
}
