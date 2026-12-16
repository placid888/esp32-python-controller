package com.esp32hud.panel.ui

import androidx.compose.foundation.layout.Arrangement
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
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.esp32hud.panel.Away
import com.esp32hud.panel.PanelRepository

/** 離開模式與定時停止：設定送給主控台，由主控台執行（手機休眠或斷線也照樣停） */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun AwayTab(now: Long) {
    val state by PanelRepository.state.collectAsStateWithLifecycle()
    val a = state.control.away
    val ok = RemoteGate(now)
    val left = a.remainingS(now)

    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = 16.dp)) {
        SectionTitle("目前狀態")
        Surface(color = MaterialTheme.colorScheme.surfaceContainer, shape = RoundedCornerShape(16.dp)) {
            Column(Modifier.fillMaxWidth().padding(16.dp)) {
                Text(
                    if (a.enabled) "● 離開模式：開啟" else "○ 離開模式：關閉",
                    style = MaterialTheme.typography.titleMedium,
                    color = if (a.enabled) Flag.Green else MaterialTheme.colorScheme.onSurfaceVariant,
                )
                Spacer(Modifier.height(6.dp))
                Text(
                    if (left >= 0) "⏱ 定時停止：剩 ${mmss(left * 1000L)}" else "⏱ 沒有設定定時停止",
                    style = MaterialTheme.typography.titleMedium,
                    color = if (left >= 0) Flag.Yellow else MaterialTheme.colorScheme.onSurfaceVariant,
                )
                if (a.reason.isNotBlank()) {
                    Spacer(Modifier.height(6.dp))
                    Text(
                        "上次自動停止：${a.reason}",
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
        }

        SectionTitle("離開模式")
        PrefSwitch(
            "離開模式",
            "遊戲裡發生下面勾選的狀況，主控台立刻停止釣魚、戰鬥與全部送鍵，並通知手機",
            a.enabled,
            enabled = ok,
        ) { on -> PanelRepository.remoteAway(on, a.kinds.ifEmpty { Away.DEFAULT_KINDS }) }
        Text(
            "觸發的狀況（開啟時至少要選一項）",
            style = MaterialTheme.typography.labelMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        FlowRow(
            Modifier.padding(vertical = 4.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            for ((kind, label) in Away.CHOICES) {
                val picked = kind in a.kinds
                FilterChip(
                    selected = picked,
                    enabled = ok && !(picked && a.enabled && a.kinds.size == 1),
                    onClick = {
                        val next = if (picked) a.kinds - kind else a.kinds + kind
                        PanelRepository.remoteAway(a.enabled, next)
                    },
                    label = { Text(label) },
                    modifier = Modifier.heightIn(min = 48.dp),
                )
            }
        }
        Text(
            "需要遊戲插件 4.5 的警示色條（主控台「遊戲警示」功能）。沒有插件時只有定時停止有效。",
            style = MaterialTheme.typography.labelMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )

        SectionTitle("定時停止")
        Text(
            "時間到時主控台停止全部操作，和按緊急停止一樣。",
            style = MaterialTheme.typography.labelMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        Spacer(Modifier.height(8.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            for (m in listOf(30, 60, 120, 240)) {
                OutlinedButton(
                    onClick = { PanelRepository.remoteTimer(m) },
                    enabled = ok,
                    modifier = Modifier.weight(1f).heightIn(min = 52.dp),
                ) { Text(if (m < 60) "$m 分" else "${m / 60} 小時", maxLines = 1) }
            }
        }
        Spacer(Modifier.height(8.dp))
        var custom by remember { mutableIntStateOf(90) }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            NumberField("自訂分鐘", custom, Modifier.weight(1f), enabled = ok) { custom = it.coerceIn(0, 1440) }
            Button(
                onClick = { PanelRepository.remoteTimer(custom) },
                enabled = ok && custom > 0,
                modifier = Modifier.weight(1f).heightIn(min = 56.dp).padding(top = 8.dp),
            ) { Text("設定") }
        }
        Spacer(Modifier.height(8.dp))
        OutlinedButton(
            onClick = { PanelRepository.remoteTimer(0) },
            enabled = ok && left >= 0,
            modifier = Modifier.fillMaxWidth().heightIn(min = 52.dp),
        ) { Text("取消定時") }
        Spacer(Modifier.height(16.dp))
    }
}
