package com.esp32hud.panel.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.esp32hud.panel.Cooldown
import com.esp32hud.panel.PanelRepository
import com.esp32hud.panel.PanelState
import com.esp32hud.panel.PartySlot

@Composable
fun StatusScreen(now: Long, wide: Boolean) {
    val state by PanelRepository.state.collectAsStateWithLifecycle()
    val session by PanelRepository.session.collectAsStateWithLifecycle()
    if (wide) {
        Row(Modifier.fillMaxSize().padding(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(16.dp)) {
            Column(Modifier.weight(1f).verticalScroll(rememberScrollState())) {
                Cooldowns(state, now)
            }
            Column(Modifier.weight(1f).verticalScroll(rememberScrollState())) {
                Party(state)
                Rhythm(state, session)
            }
        }
    } else {
        Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = 16.dp)) {
            Cooldowns(state, now)
            Party(state)
            Rhythm(state, session)
            Spacer(Modifier.height(16.dp))
        }
    }
}

@Composable
private fun Cooldowns(state: PanelState, now: Long) {
    SectionTitle("技能冷卻")
    if (state.cooldowns.isEmpty()) {
        EmptyNote("戰鬥循環啟動後會列出各技能是否就緒。冷卻長度是觀察圖示變化學來的，每個技能轉過一輪才有倒數。")
        return
    }
    // 收到後在本機往前推算，讓倒數平順
    val driftDs = ((now - state.cooldownAtMs) / 100).toInt().coerceAtLeast(0)
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        state.cooldowns.forEach { CooldownRow(it, state.names?.bySlot?.get(it.label) ?: it.label, driftDs) }
    }
}

@Composable
private fun CooldownRow(c: Cooldown, name: String, driftDs: Int) {
    val elapsed = if (c.ready) 0 else c.elapsedDs + driftDs
    val remainDs = if (c.estDs > 0) (c.estDs - elapsed).coerceAtLeast(0) else -1
    // 冷卻是正常狀態，不用紅色；快好了才轉黃、就緒轉綠
    val color = when {
        c.ready -> Flag.Green
        remainDs in 0..15 -> Flag.Yellow
        else -> MaterialTheme.colorScheme.secondary
    }
    val right = when {
        c.ready -> "就緒"
        remainDs > 0 -> "%.1f 秒".format(remainDs / 10f)
        remainDs == 0 -> "即將就緒"
        else -> "冷卻中 %.0f 秒".format(elapsed / 10f)
    }
    Surface(color = MaterialTheme.colorScheme.surfaceContainer, shape = RoundedCornerShape(10.dp)) {
        Column(Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 10.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(name, style = MaterialTheme.typography.titleMedium, modifier = Modifier.weight(1f))
                Text(right, style = MaterialTheme.typography.titleMedium, color = color)
            }
            Spacer(Modifier.height(6.dp))
            val frac = when {
                c.ready -> 1f
                c.estDs > 0 -> elapsed.toFloat() / c.estDs
                else -> 0f
            }
            Meter(frac, color)
        }
    }
}

@Composable
private fun Party(state: PanelState) {
    SectionTitle("隊伍血量")
    if (!state.partyEnabled || state.party.isEmpty()) {
        EmptyNote("主控台的團隊治療模組啟用後，這裡會顯示 5 人血量。")
        return
    }
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        state.party.forEachIndexed { i, p -> PartyRow(i + 1, p) }
    }
}

@Composable
private fun PartyRow(index: Int, p: PartySlot) {
    val (color, text) = when (p.status) {
        1 -> MaterialTheme.colorScheme.outline to "空位"
        2 -> Flag.Red to "死亡"
        3 -> Flag.Purple to "超距"
        else -> when {
            p.hp >= 70 -> Flag.Green to "${p.hp}%"
            p.hp >= 35 -> Flag.Yellow to "${p.hp}%"
            else -> Flag.Red to "${p.hp}%"
        }
    }
    Row(verticalAlignment = Alignment.CenterVertically) {
        Text(
            "P$index",
            style = MaterialTheme.typography.labelLarge,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.width(32.dp),
        )
        Meter(if (p.status == 0) p.hp / 100f else 0f, color, Modifier.weight(1f), height = 18.dp)
        Text(
            text,
            style = MaterialTheme.typography.titleSmall,
            color = color,
            textAlign = TextAlign.End,
            modifier = Modifier.width(56.dp),
        )
    }
}

@Composable
private fun Rhythm(state: PanelState, session: List<Int>) {
    SectionTitle("最近 60 秒節奏（${state.curveUnit}）")
    if (state.curve.size < 2) {
        EmptyNote("戰鬥中每 2 秒更新一次送鍵節奏。")
    } else {
        ChartCard(state.curve.map { it.toFloat() }, Flag.Blue, "峰值 ${state.curve.maxOrNull() ?: 0}")
    }
    SectionTitle("本次連線全程", trailing = {
        if (session.isNotEmpty()) TextButton(onClick = { PanelRepository.clearSession() }) { Text("清除") }
    })
    if (session.size < 2) {
        EmptyNote("手機會自行累積施放期間的節奏，最長保留 2 小時，CYD 沒有這個功能。")
    } else {
        val avg = session.average().toInt()
        ChartCard(session.map { it.toFloat() }, Flag.Green, "平均 $avg · ${mmss(session.size * 2_000L)}")
    }
}

@Composable
private fun ChartCard(values: List<Float>, color: androidx.compose.ui.graphics.Color, caption: String) {
    Surface(color = MaterialTheme.colorScheme.surfaceContainer, shape = RoundedCornerShape(12.dp)) {
        Column(Modifier.fillMaxWidth().padding(12.dp)) {
            LineChart(values, color, Modifier.fillMaxWidth().height(140.dp))
            Spacer(Modifier.height(6.dp))
            Text(caption, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}
