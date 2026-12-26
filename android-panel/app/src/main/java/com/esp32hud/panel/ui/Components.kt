package com.esp32hud.panel.ui

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.esp32hud.panel.PanelState
import com.esp32hud.panel.StopState

/** 賽道旗號：依整體狀態決定顏色與字樣 */
data class TrackStatus(val color: Color, val word: String, val detail: String)

fun trackStatus(s: PanelState, nowMs: Long, stop: StopState): TrackStatus {
    val alive = s.linkAlive(nowMs)
    val l = s.live
    return when {
        s.lastRxMs == 0L -> TrackStatus(Flag.Idle, "等待主控台", "開啟主控台的多機顯示並加入這支手機")
        !alive -> TrackStatus(Flag.Red, "主控台失聯", "超過 4 秒沒有收到資料")
        stop == StopState.CONFIRMED && !l.running -> TrackStatus(Flag.Red, "已急停", "主控台已確認停止全部操作")
        l.identity == 2 -> TrackStatus(Flag.Red, "身分不符", "角色與設定檔不一致")
        l.heartbeat == 3 -> TrackStatus(Flag.Red, "插件失聯", "遊戲插件沒有心跳")
        l.running && l.dryRun -> TrackStatus(Flag.Yellow, "模擬中", "只判斷、不送鍵")
        l.running && l.foreground == 2 -> TrackStatus(Flag.Yellow, "暫停送鍵", "魔獸不在前景")
        l.running && l.paused -> TrackStatus(Flag.Yellow, "已暫停送鍵", "戰鬥循環照跑")
        l.running && l.aoe -> TrackStatus(Flag.Yellow, "施放中 · AoE", "群怪模式")
        l.running -> TrackStatus(Flag.Green, "施放中", "單體模式")
        s.fish.armed -> TrackStatus(Flag.Blue, "自動釣魚", s.fish.state.ifBlank { "等待上鉤" })
        else -> TrackStatus(Flag.Idle, "待命", "戰鬥循環未啟動")
    }
}

/** 頂部旗號列：整條跟著狀態變色，右側永遠是緊急停止 */
@Composable
fun FlagStrip(
    status: TrackStatus,
    title: String,
    stop: StopState,
    onStop: () -> Unit,
    modifier: Modifier = Modifier,
    insetSides: WindowInsetsSides = WindowInsetsSides.Top + WindowInsetsSides.Horizontal,
) {
    val bg by animateColorAsState(status.color, tween(220), label = "flag")
    val fg = Flag.on(status.color)
    Row(
        modifier
            .fillMaxWidth()
            .background(bg)
            // 旗號色延伸到狀態列底下，內容避開狀態列與瀏海
            .windowInsetsPadding(WindowInsets.safeDrawing.only(insetSides))
            .padding(start = 16.dp, end = 8.dp, top = 6.dp, bottom = 6.dp)
            .semantics { contentDescription = "狀態：${status.word}" },
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text(status.word, style = MaterialTheme.typography.titleLarge, color = fg, maxLines = 1)
            Text(
                title.ifBlank { status.detail },
                style = MaterialTheme.typography.bodySmall,
                color = fg.copy(alpha = 0.82f),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        Spacer(Modifier.width(8.dp))
        val onRed = status.color == Flag.Red
        Button(
            onClick = onStop,
            modifier = Modifier.heightIn(min = 52.dp),
            shape = RoundedCornerShape(10.dp),
            colors = ButtonDefaults.buttonColors(
                containerColor = if (onRed) Color(0xFF0B0E13) else Flag.Red,
                contentColor = Color.White,
            ),
        ) {
            Text(
                when (stop) {
                    StopState.SENDING -> "傳送中…"
                    StopState.CONFIRMED -> "✓ 已停止"
                    StopState.FAILED -> "未確認 · 再按"
                    StopState.IDLE -> "緊急停止"
                },
                style = MaterialTheme.typography.labelLarge,
            )
        }
    }
}

/** 區塊標題 */
@Composable
fun SectionTitle(text: String, modifier: Modifier = Modifier, trailing: @Composable (() -> Unit)? = null) {
    Row(
        modifier.fillMaxWidth().padding(top = 20.dp, bottom = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            text,
            style = MaterialTheme.typography.titleMedium,
            color = MaterialTheme.colorScheme.onSurface,
            modifier = Modifier.weight(1f),
        )
        trailing?.invoke()
    }
}

/** 計時塔一列：左側狀態圓點、標籤、右側等寬數值 */
@Composable
fun TowerRow(label: String, value: String, color: Color, modifier: Modifier = Modifier) {
    Row(
        modifier
            .fillMaxWidth()
            .heightIn(min = 44.dp)
            .background(MaterialTheme.colorScheme.surfaceContainer)
            .padding(horizontal = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(Modifier.size(10.dp).clip(CircleShape).background(color))
        Text(
            label,
            style = MaterialTheme.typography.labelLarge,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.padding(start = 12.dp).width(64.dp),
            maxLines = 1,
        )
        Text(
            value,
            style = MaterialTheme.typography.titleMedium,
            color = color,
            modifier = Modifier.weight(1f),
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

/** 水平比例條（隊伍血量、技能傷害、冷卻進度） */
@Composable
fun Meter(
    fraction: Float,
    color: Color,
    modifier: Modifier = Modifier,
    height: Dp = 8.dp,
    marker: Float? = null,
) {
    val track = MaterialTheme.colorScheme.surfaceContainerHighest
    Canvas(modifier.fillMaxWidth().height(height).clip(RoundedCornerShape(height / 2))) {
        drawRect(track)
        drawRect(color, size = size.copy(width = size.width * fraction.coerceIn(0f, 1f)))
        if (marker != null) {
            val x = size.width * marker.coerceIn(0f, 1f)
            drawLine(Color.White, Offset(x, 0f), Offset(x, size.height), strokeWidth = 2.dp.toPx())
        }
    }
}

/** 折線圖：資料點等距、底部填色；highlightLast 標出最新一點 */
@Composable
fun LineChart(
    values: List<Float>,
    color: Color,
    modifier: Modifier = Modifier,
    best: Int? = null,
) {
    val grid = MaterialTheme.colorScheme.outlineVariant
    Canvas(modifier) {
        val w = size.width
        val h = size.height
        for (i in 1..3) {
            val y = h * i / 4f
            drawLine(grid, Offset(0f, y), Offset(w, y), strokeWidth = 1f)
        }
        if (values.size < 2) return@Canvas
        val max = (values.maxOrNull() ?: 1f).coerceAtLeast(1f) * 1.1f
        val step = w / (values.size - 1)
        val line = Path()
        val fill = Path()
        values.forEachIndexed { i, v ->
            val x = i * step
            val y = h - (v / max) * h
            if (i == 0) {
                line.moveTo(x, y); fill.moveTo(x, h); fill.lineTo(x, y)
            } else {
                line.lineTo(x, y); fill.lineTo(x, y)
            }
        }
        fill.lineTo(w, h)
        fill.close()
        drawPath(fill, color.copy(alpha = 0.14f))
        drawPath(line, color, style = Stroke(width = 2.5.dp.toPx()))
        val lastY = h - (values.last() / max) * h
        drawCircle(color, radius = 4.dp.toPx(), center = Offset(w, lastY))
        if (best != null && best in values.indices) {
            val bx = best * step
            val by = h - (values[best] / max) * h
            drawCircle(Flag.Purple, radius = 5.dp.toPx(), center = Offset(bx, by))
        }
    }
}

/** 空狀態：說明為什麼沒資料、要怎麼做 */
@Composable
fun EmptyNote(text: String, modifier: Modifier = Modifier) {
    Surface(
        modifier.fillMaxWidth(),
        color = MaterialTheme.colorScheme.surfaceContainerLow,
        shape = RoundedCornerShape(12.dp),
    ) {
        Text(
            text,
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.padding(16.dp),
        )
    }
}

/** 數字縮寫：12345 → 12.3K */
fun compact(v: Double): String = when {
    v >= 1_000_000 -> "%.2fM".format(v / 1_000_000)
    v >= 1_000 -> "%.1fK".format(v / 1_000)
    else -> "%.0f".format(v)
}

fun mmss(ms: Long): String {
    val s = (ms / 1000).coerceAtLeast(0)
    return if (s >= 3600) "%d:%02d:%02d".format(s / 3600, s / 60 % 60, s % 60) else "%d:%02d".format(s / 60, s % 60)
}
