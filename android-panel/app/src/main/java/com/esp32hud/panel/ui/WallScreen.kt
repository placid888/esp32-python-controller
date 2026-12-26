package com.esp32hud.panel.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Add
import androidx.compose.material.icons.outlined.ChevronRight
import androidx.compose.material.icons.outlined.Info
import androidx.compose.material.icons.outlined.Paid
import androidx.compose.material.icons.outlined.Remove
import androidx.compose.material.icons.outlined.WarningAmber
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.toggleableState
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.esp32hud.panel.PanelCell
import com.esp32hud.panel.PanelPage
import com.esp32hud.panel.StopState

/** S31 畫面的尺寸；下面所有座標都用它，再放大縮小到手機螢幕 */
private const val W = 1024f
private const val H = 608f

/** 橫的、直的各放大幾倍；字跟著直的，手機比較寬時格子變寬、字不變形 */
private class Wall(val sx: Float, val sy: Float) {
    fun x(v: Number): Dp = (v.toFloat() * sx).dp
    fun y(v: Number): Dp = (v.toFloat() * sy).dp
    fun at(x: Number, y: Number, w: Number, h: Number): Modifier = Modifier.offset(x(x), y(y)).size(x(w), y(h))
}

/** 和 S31 同一個版面的控制台，橫向全螢幕用：同一格在同一個位置，一頁看完不用捲 */
@Composable
internal fun WallScreen(
    p: PanelPage,
    enabled: Boolean,
    stop: StopState,
    onTab: (Int) -> Unit,
    onTap: (PanelCell, Int) -> Unit,
    onStop: () -> Unit,
    onLeave: () -> Unit,
) {
    Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) {
        BoxWithConstraints(Modifier.windowInsetsPadding(WindowInsets.displayCutout).fillMaxSize()) {
            val w = Wall(maxWidth.value / W, maxHeight.value / H)
            if (p.head.isBlank()) Tabs(w, p, onTab)
            StopAndLeave(w, stop, onStop, onLeave)
            Head(w, p)
            if (p.lostPage != 0) {
                Surface(onClick = { onTab(p.lostPage) }, color = Color(0xFFB91C1C), contentColor = Color.White, shape = RoundedCornerShape(8.dp), modifier = w.at(40, 92, 944, 50)) {
                    Row(Modifier.padding(horizontal = 12.dp), verticalAlignment = Alignment.CenterVertically) {
                        Icon(Icons.Outlined.WarningAmber, contentDescription = null, Modifier.size(w.y(30)))
                        Say(w, "抓不到遊戲色塊，已停止送按鍵，按這裡處理", 27, Color.White, Modifier.padding(start = 8.dp))
                    }
                }
            } else {
                Line(w, p)
            }
            val top = p.cells.minOfOrNull { it.row } ?: 3
            when {
                p.skill.isNotBlank() -> Now(w, p)
                p.text.isNotBlank() -> Box(w.at(40, 148, 944, top * 110 - 2).verticalScroll(rememberScrollState())) {
                    Say(w, p.text, 27, MaterialTheme.colorScheme.onSurface, lines = 99)
                }
                p.rows.isNotEmpty() || p.tips.isNotEmpty() -> Rows(w, p, w.at(40, 148, 944, top * 110 - 2))
            }
            p.cells.forEach { c -> WallCell(w, c, enabled && c.tappable) { onTap(c, it) } }
        }
    }
}

/** 字的大小跟著版面走，放大字型的人用直向的控制台 */
@Composable
private fun Say(w: Wall, s: String, px: Int, color: Color, modifier: Modifier = Modifier, lines: Int = 1, weight: FontWeight = FontWeight.Medium) {
    val size = with(LocalDensity.current) { w.y(px).toSp() }
    Text(s, modifier, color = color, fontSize = size, lineHeight = size * 1.3f, fontWeight = weight, maxLines = lines, overflow = TextOverflow.Ellipsis)
}

@Composable
private fun Tabs(w: Wall, p: PanelPage, onTab: (Int) -> Unit) {
    p.tabs.forEachIndexed { i, (name, id) ->
        val on = id == p.root
        Surface(
            onClick = { onTab(id) },
            color = if (on) Flag.Blue else MaterialTheme.colorScheme.surfaceContainerLow,
            contentColor = if (on) Flag.on(Flag.Blue) else MaterialTheme.colorScheme.onSurfaceVariant,
            shape = RoundedCornerShape(w.y(14)),
            modifier = w.at(40 + i * 84, 6, 78, 80).semantics {
                role = Role.Tab
                selected = on
            },
        ) {
            Box(contentAlignment = Alignment.Center) { Say(w, name, 29, if (on) Flag.on(Flag.Blue) else MaterialTheme.colorScheme.onSurfaceVariant) }
        }
    }
}

@Composable
private fun StopAndLeave(w: Wall, stop: StopState, onStop: () -> Unit, onLeave: () -> Unit) {
    val word = when (stop) {
        StopState.SENDING -> "傳送中…"
        StopState.CONFIRMED -> "已停止"
        StopState.FAILED -> "再按一次"
        StopState.IDLE -> "緊急停止"
    }
    Surface(onClick = onStop, color = Flag.Red, shape = RoundedCornerShape(w.y(14)), modifier = w.at(722, 6, 150, 80)) {
        Box(contentAlignment = Alignment.Center) { Say(w, word, 29, Color.White) }
    }
    Surface(onClick = onLeave, color = MaterialTheme.colorScheme.surfaceContainerHigh, shape = RoundedCornerShape(w.y(14)), modifier = w.at(884, 6, 100, 80)) {
        Box(contentAlignment = Alignment.Center) { Say(w, "離開", 29, MaterialTheme.colorScheme.onSurface) }
    }
}

@Composable
private fun Head(w: Wall, p: PanelPage) {
    if (p.head.isBlank()) return
    val color = when {
        p.good -> Flag.Green
        p.warn -> Flag.Yellow
        else -> MaterialTheme.colorScheme.onSurface
    }
    if (p.best.isBlank()) {
        Say(w, p.head, 48, color, w.at(40, 12, 670, 72))
        return
    }
    Say(w, p.head, 40, color, w.at(40, 16, 340, 60))
    Column(w.at(390, 8, 324, 80)) {
        Say(w, "最痛的一下", 21, MaterialTheme.colorScheme.onSurfaceVariant)
        Say(w, p.best, 30, hitColor(p.hit) ?: MaterialTheme.colorScheme.onSurface)
    }
}

/** 分頁下面那一行；總覽放角色狀態 */
@Composable
private fun Line(w: Wall, p: PanelPage) {
    if (p.stats.isEmpty()) {
        Say(w, p.line, 27, if (p.warn) Flag.Yellow else MaterialTheme.colorScheme.onSurfaceVariant, w.at(40, 96, 944, 44))
        return
    }
    Row(w.at(40, 92, 944, 42), horizontalArrangement = Arrangement.spacedBy(w.x(28)), verticalAlignment = Alignment.CenterVertically) {
        p.stats.forEach { s ->
            Row(verticalAlignment = Alignment.CenterVertically) {
                val tint = if (s.warn || s.icon == 0) Flag.Yellow else MaterialTheme.colorScheme.primary
                Icon(panelIcon(s.icon) ?: Icons.Outlined.Paid, contentDescription = null, Modifier.size(w.y(28)), tint = tint)
                Say(w, s.text, 27, if (s.warn) Flag.Yellow else MaterialTheme.colorScheme.onSurface, Modifier.padding(start = 6.dp))
            }
        }
    }
    p.xp?.let { Meter(it / 100f, Flag.Blue, Modifier.offset(w.x(40), w.y(138)).width(w.x(944)), height = w.y(8)) }
}

/** 戰鬥與釣魚畫面：剛按的技能或剛釣到的東西 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Now(w: Wall, p: PanelPage) {
    val gray = MaterialTheme.colorScheme.onSurfaceVariant
    val plain = MaterialTheme.colorScheme.onSurface
    Surface(
        color = Color.Transparent,
        border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
        shape = RoundedCornerShape(w.y(14)),
        modifier = w.at(40, 152, 623, 208),
    ) {
        Column(Modifier.padding(horizontal = w.x(20), vertical = w.y(8))) {
            Row {
                Say(w, p.label, 23, gray)
                hitColor(p.hit)?.let { Say(w, p.hit.word, 23, it, Modifier.padding(start = 10.dp)) }
            }
            Say(w, p.skill, 50, p.ink ?: hitColor(p.hit) ?: plain)
            Spacer(Modifier.weight(1f))
            if (p.recent.isNotEmpty()) {
                Say(w, "再之前", 23, gray)
                // 放不下的整格不顯示，不要每格都截掉一半
                FlowRow(Modifier.padding(top = 2.dp), horizontalArrangement = Arrangement.spacedBy(6.dp), maxLines = 1) {
                    p.recent.forEachIndexed { i, r ->
                        Surface(color = MaterialTheme.colorScheme.surfaceContainerHigh, shape = RoundedCornerShape(6.dp)) {
                            Say(w, r.name, 25, r.ink ?: hitColor(r.hit) ?: if (i < 2) plain else gray, Modifier.padding(horizontal = 8.dp, vertical = 2.dp))
                        }
                    }
                }
            }
        }
    }
    p.info.forEachIndexed { i, (k, v) ->
        Column(w.at(684 + i * 156, 156, 150, 96)) {
            Say(w, k, 23, gray)
            Say(w, v, 38, plain)
        }
    }
}

/** 報告與釣到的清單：名稱、長條、數字，下面是提醒 */
@Composable
private fun Rows(w: Wall, p: PanelPage, modifier: Modifier) {
    val plain = MaterialTheme.colorScheme.onSurface
    Column(modifier) {
        p.rows.forEach { r ->
            Row(Modifier.fillMaxWidth().height(w.y(54)), verticalAlignment = Alignment.CenterVertically) {
                Say(w, r.name, 29, r.ink ?: hitColor(r.hit) ?: plain, Modifier.width(w.x(300)))
                Meter(r.part, hitColor(r.hit) ?: Flag.Blue, Modifier.padding(horizontal = w.x(24)).weight(1f), height = w.y(16))
                Say(w, r.text, 25, plain, Modifier.width(w.x(300)))
            }
        }
        val each = if (p.rows.isEmpty()) 60 else 42
        p.tips.forEach {
            Row(Modifier.fillMaxWidth().height(w.y(each)), verticalAlignment = Alignment.CenterVertically) {
                Icon(Icons.Outlined.Info, contentDescription = null, Modifier.size(w.y(27)), tint = Flag.Yellow)
                Say(w, it, 27, plain, Modifier.padding(start = 8.dp))
            }
        }
    }
}

@Composable
private fun WallCell(w: Wall, c: PanelCell, enabled: Boolean, onTap: (Int) -> Unit) {
    val gap = 13f
    val cw = (944 + gap) / c.cols - gap
    val box = w.at(40 + c.col * (cw + gap), 152 + c.row * 110, c.span * cw + (c.span - 1) * gap, 98)
    val shape = RoundedCornerShape(w.y(14))
    val (bg, fg, sub) = tileColors(c)
    if (c.kind == "step") {
        Surface(color = bg, shape = shape, modifier = box) { Step(w, c, enabled, onTap) }
        return
    }
    val body: @Composable () -> Unit = { Body(w, c, fg, sub) }
    if (c.kind == "still") {
        Surface(color = bg, shape = shape, border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant), modifier = box, content = body)
        return
    }
    val toggle = box.semantics {
        c.on?.let {
            role = Role.Switch
            toggleableState = if (it) ToggleableState.On else ToggleableState.Off
        }
    }
    Surface(onClick = { onTap(0) }, enabled = enabled, color = bg, shape = shape, modifier = toggle, content = body)
}

@Composable
private fun Body(w: Wall, c: PanelCell, fg: Color, sub: Color) {
    val keys = c.cols > 3
    Column(
        Modifier.fillMaxSize().padding(horizontal = w.x(if (keys) 6 else 18), vertical = w.y(6)),
        verticalArrangement = Arrangement.Center,
        horizontalAlignment = if (keys) Alignment.CenterHorizontally else Alignment.Start,
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            panelIcon(c.icon).takeIf { c.on == null && !keys }?.let {
                Icon(it, contentDescription = null, Modifier.size(w.y(30)), tint = tileMark(c, fg))
                Spacer(Modifier.width(w.x(10)))
            }
            Say(w, c.label, 30, fg)
        }
        if (c.value.isNotBlank() || c.on != null) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Say(w, c.value, 23, sub, if (keys) Modifier else Modifier.weight(1f))
                if (c.on != null) {
                    Knob(w, c.on)
                } else if (c.kind == "open" || c.kind == "quest") {
                    Icon(Icons.Outlined.ChevronRight, contentDescription = null, Modifier.size(w.y(28)), tint = sub)
                }
            }
        }
        c.bar?.let { Meter(it, Flag.Blue, Modifier.padding(top = w.y(4)), height = w.y(6)) }
    }
}

/** 開關的樣子；整格都能按，它自己不用收觸控 */
@Composable
private fun Knob(w: Wall, on: Boolean) {
    val track = if (on) Flag.Green else MaterialTheme.colorScheme.surfaceContainerHighest
    Box(
        Modifier.size(w.y(58), w.y(30)).background(track, RoundedCornerShape(50)).padding(w.y(3)),
        contentAlignment = if (on) Alignment.CenterEnd else Alignment.CenterStart,
    ) {
        Box(Modifier.size(w.y(24)).background(if (on) Color(0xFF172B22) else MaterialTheme.colorScheme.onSurfaceVariant, RoundedCornerShape(50)))
    }
}

@Composable
private fun Step(w: Wall, c: PanelCell, enabled: Boolean, onTap: (Int) -> Unit) {
    val button: @Composable (Int) -> Unit = { by ->
        Surface(
            onClick = { onTap(by) },
            enabled = enabled,
            color = MaterialTheme.colorScheme.surfaceContainerHighest,
            shape = RoundedCornerShape(w.y(10)),
            modifier = Modifier.width(w.x(68)).fillMaxHeight(),
        ) {
            Box(contentAlignment = Alignment.Center) {
                Icon(
                    if (by < 0) Icons.Outlined.Remove else Icons.Outlined.Add,
                    contentDescription = "${c.label} ${if (by < 0) "減少" else "增加"}",
                    Modifier.size(w.y(30)),
                    tint = MaterialTheme.colorScheme.primary,
                )
            }
        }
    }
    Row(Modifier.fillMaxSize().padding(w.y(8)), verticalAlignment = Alignment.CenterVertically) {
        button(-1)
        Column(Modifier.weight(1f).semantics { contentDescription = "${c.label} ${c.value}" }, horizontalAlignment = Alignment.CenterHorizontally) {
            Say(w, c.label, 22, MaterialTheme.colorScheme.onSurfaceVariant)
            Say(w, c.value, 32, MaterialTheme.colorScheme.onSurface)
        }
        button(1)
    }
}
