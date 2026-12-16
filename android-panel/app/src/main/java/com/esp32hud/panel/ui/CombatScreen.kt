package com.esp32hud.panel.ui

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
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
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.esp32hud.panel.LiveState
import com.esp32hud.panel.PanelRepository
import com.esp32hud.panel.PanelState
import com.esp32hud.panel.Tile
import kotlinx.coroutines.launch

@Composable
fun CombatScreen(now: Long, wide: Boolean) {
    val state by PanelRepository.state.collectAsStateWithLifecycle()
    val prefs by PanelRepository.prefs.collectAsStateWithLifecycle()
    val alive = state.linkAlive(now)
    val tiles = selectedTiles(state, prefs.tileIds)

    if (wide) {
        Row(Modifier.fillMaxSize().padding(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(16.dp)) {
            Column(Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(vertical = 16.dp)) {
                KeyPanel(state.live)
                Spacer(Modifier.height(12.dp))
                Controls(state, alive)
            }
            Column(Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(vertical = 16.dp)) {
                Tower(tiles, columns = 1)
            }
        }
    } else {
        Column(
            Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = 16.dp, vertical = 16.dp)
        ) {
            KeyPanel(state.live)
            Spacer(Modifier.height(12.dp))
            Controls(state, alive)
            SectionTitle("資訊格")
            Tower(tiles, columns = 1)
            Spacer(Modifier.height(16.dp))
        }
    }
}

fun selectedTiles(state: PanelState, ids: List<String>): List<Tile> {
    if (ids.isEmpty() || state.tilesAll.isEmpty()) return state.tiles
    val byId = state.tilesAll.associateBy { it.id }
    return ids.mapNotNull { byId[it] }
}

@Composable
private fun KeyPanel(live: LiveState) {
    Surface(color = MaterialTheme.colorScheme.surfaceContainer, shape = RoundedCornerShape(16.dp)) {
        Column(Modifier.fillMaxWidth().padding(16.dp)) {
            Row(verticalAlignment = Alignment.Bottom) {
                val noKey = live.key == "—" || live.key.isBlank()
                Text(
                    if (noKey) "—" else live.key,
                    style = if (noKey) MaterialTheme.typography.displaySmall else MaterialTheme.typography.displayLarge,
                    color = if (live.running) Flag.Yellow else MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 1,
                )
                Spacer(Modifier.width(16.dp))
                Column(Modifier.weight(1f).padding(bottom = 12.dp)) {
                    Text(
                        live.skill.ifBlank { "—" },
                        style = MaterialTheme.typography.headlineSmall,
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis,
                    )
                    if (live.running && live.paused) {
                        Text("已暫停送鍵", style = MaterialTheme.typography.titleMedium, color = Flag.Yellow)
                    }
                    Text(
                        "APM ${live.apm}",
                        style = MaterialTheme.typography.titleMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
            if (live.keyHistory.isNotEmpty()) {
                Spacer(Modifier.height(8.dp))
                Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    val hist = live.keyHistory.takeLast(8)
                    hist.forEachIndexed { i, k ->
                        val newest = i == hist.lastIndex
                        Box(
                            Modifier
                                .clip(RoundedCornerShape(8.dp))
                                .background(
                                    if (newest) Flag.Yellow else MaterialTheme.colorScheme.surfaceContainerHighest
                                )
                                .padding(horizontal = 10.dp, vertical = 4.dp)
                        ) {
                            Text(
                                k,
                                style = MaterialTheme.typography.labelLarge,
                                color = if (newest) Flag.on(Flag.Yellow) else MaterialTheme.colorScheme.onSurface,
                            )
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun Controls(state: PanelState, alive: Boolean) {
    val live = state.live
    HoldToStart(
        running = live.running,
        requireHold = state.longPressStart,
        enabled = alive,
        onToggle = { PanelRepository.toggleCombat() },
    )
    if (live.running) {
        Spacer(Modifier.height(8.dp))
        // 暫停只停送鍵，戰鬥循環照跑；比「停止施放」輕，跑位或過場時用
        if (live.paused) {
            Button(
                onClick = { PanelRepository.remote("pause", "0") },
                enabled = alive,
                colors = ButtonDefaults.buttonColors(containerColor = Flag.Yellow, contentColor = Flag.on(Flag.Yellow)),
                modifier = Modifier.fillMaxWidth().heightIn(min = 52.dp),
            ) { Text("繼續送鍵", style = MaterialTheme.typography.titleMedium) }
        } else {
            OutlinedButton(
                onClick = { PanelRepository.remote("pause", "1") },
                enabled = alive,
                modifier = Modifier.fillMaxWidth().heightIn(min = 52.dp),
            ) { Text("暫停送鍵（戰鬥循環照跑）") }
        }
    }
    Spacer(Modifier.height(12.dp))
    Text("目標", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
    Spacer(Modifier.height(4.dp))
    SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
        listOf(false to "單體", true to "群怪 AoE").forEachIndexed { i, (aoe, label) ->
            SegmentedButton(
                selected = live.aoe == aoe,
                onClick = { if (live.aoe != aoe) PanelRepository.toggleAoe() },
                enabled = alive,
                shape = SegmentedButtonDefaults.itemShape(i, 2),
            ) { Text(label) }
        }
    }
    Spacer(Modifier.height(12.dp))
    Text("場景", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
    Spacer(Modifier.height(4.dp))
    val scenes = listOf("solo" to "單刷", "dungeon" to "副本", "dummy" to "木樁")
    SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
        scenes.forEachIndexed { i, (id, label) ->
            SegmentedButton(
                selected = live.scene == id,
                onClick = { PanelRepository.setScene(id) },
                enabled = alive,
                shape = SegmentedButtonDefaults.itemShape(i, scenes.size),
            ) { Text(label) }
        }
    }
}

/** 停止點一下；啟動需按住 0.5 秒（主控台可關閉此防誤觸） */
@Composable
private fun HoldToStart(running: Boolean, requireHold: Boolean, enabled: Boolean, onToggle: () -> Unit) {
    val progress = remember { Animatable(0f) }
    val scope = rememberCoroutineScope()
    val haptic = LocalHapticFeedback.current
    val bg: Color = when {
        !enabled -> MaterialTheme.colorScheme.surfaceContainerHigh
        running -> MaterialTheme.colorScheme.surfaceContainerHighest
        else -> Flag.Green.copy(alpha = 0.18f)
    }
    val label = when {
        !enabled -> "未連線"
        running -> "停止施放"
        requireHold -> "按住 0.5 秒啟動"
        else -> "啟動施放"
    }
    val fg = when {
        !enabled -> MaterialTheme.colorScheme.onSurfaceVariant
        running -> Flag.Red
        else -> Flag.Green
    }
    Box(
        Modifier
            .fillMaxWidth()
            .heightIn(min = 64.dp)
            .clip(RoundedCornerShape(14.dp))
            .background(bg)
            .semantics {
                role = Role.Button
                onClick(label = label) { if (enabled) onToggle(); enabled }
            }
            .pointerInput(running, requireHold, enabled) {
                if (!enabled) return@pointerInput
                detectTapGestures(
                    onPress = {
                        if (running || !requireHold) {
                            if (tryAwaitRelease()) onToggle()
                            return@detectTapGestures
                        }
                        val anim = scope.launch {
                            progress.snapTo(0f)
                            progress.animateTo(1f, tween(500, easing = LinearEasing))
                            haptic.performHapticFeedback(HapticFeedbackType.LongPress)
                            onToggle()
                        }
                        tryAwaitRelease()
                        if (progress.value < 1f) anim.cancel()
                        scope.launch { progress.snapTo(0f) }
                    },
                )
            },
        contentAlignment = Alignment.Center,
    ) {
        if (progress.value > 0f) {
            Box(
                Modifier
                    .align(Alignment.CenterStart)
                    .fillMaxWidth(progress.value)
                    .height(64.dp)
                    .background(Flag.Green.copy(alpha = 0.45f))
            )
        }
        Text(label, style = MaterialTheme.typography.titleLarge, color = fg, textAlign = TextAlign.Center)
    }
}

@Composable
private fun Tower(tiles: List<Tile>, columns: Int) {
    if (tiles.isEmpty()) {
        EmptyNote("主控台連線後會顯示資訊格。可在「系統 → 資訊格」自選要看的項目與順序。")
        return
    }
    Column(Modifier.clip(RoundedCornerShape(12.dp)), verticalArrangement = Arrangement.spacedBy(2.dp)) {
        tiles.chunked(columns).forEach { row ->
            Row(horizontalArrangement = Arrangement.spacedBy(2.dp)) {
                row.forEach { t ->
                    TowerRow(t.label, t.value, Flag.ofCode(t.color), Modifier.weight(1f))
                }
            }
        }
    }
}
