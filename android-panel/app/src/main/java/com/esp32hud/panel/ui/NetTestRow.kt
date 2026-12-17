package com.esp32hud.panel.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.esp32hud.panel.NetSpeedTest
import kotlinx.coroutines.launch

/** 「測試連線速度」：量手機到主控台這整段路，建議適合的傳送方式 */
@Composable
internal fun NetTestRow(current: Int, onApply: (Int) -> Unit) {
    val st by NetSpeedTest.state.collectAsStateWithLifecycle()
    val scope = rememberCoroutineScope()
    val running = st is NetSpeedTest.State.Running
    Column(Modifier.fillMaxWidth().padding(top = 8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        OutlinedButton(
            onClick = { scope.launch { NetSpeedTest.run() } },
            enabled = !running,
            modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp),
        ) { Text(if (running) "測試中…" else "測試連線速度（約用 3 MB）") }
        when (val s = st) {
            is NetSpeedTest.State.Running -> {
                LinearProgressIndicator(progress = { s.progress }, modifier = Modifier.fillMaxWidth())
                Text(s.phase, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            is NetSpeedTest.State.Failed -> Text(
                s.message,
                style = MaterialTheme.typography.labelMedium,
                color = MaterialTheme.colorScheme.error,
            )
            is NetSpeedTest.State.Done -> {
                val r = s.result
                val speed = when {
                    r.okMbps == 0 -> "連 1 Mbps 都不穩"
                    r.topReached -> "${r.okMbps} Mbps 以上"
                    else -> "約 ${r.okMbps} Mbps"
                }
                Text(
                    "延遲 ${r.pingMs} ms · 穩定速度 $speed",
                    style = MaterialTheme.typography.bodyMedium,
                )
                Text(
                    "各段掉包：" + NetSpeedTest.STEPS_MBPS.indices.joinToString("、") { i ->
                        "${NetSpeedTest.STEPS_MBPS[i]}M ${"%.0f".format(r.lossPct[i])}%"
                    },
                    style = MaterialTheme.typography.labelMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(
                        "建議：${NetSpeedTest.qualityName(r.suggest)}" + if (r.suggest == current) "（目前就是）" else "",
                        style = MaterialTheme.typography.labelLarge,
                        modifier = Modifier.weight(1f),
                    )
                    if (r.suggest != current) {
                        FilledTonalButton(onClick = { onApply(r.suggest) }, modifier = Modifier.heightIn(min = 48.dp)) {
                            Text("套用")
                        }
                    }
                }
            }
            NetSpeedTest.State.Idle -> Text(
                "量手機到這台電腦整段路的延遲與速度（含 Tailscale），並建議傳送方式。",
                style = MaterialTheme.typography.labelMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}
