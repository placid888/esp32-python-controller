package com.esp32hud.panel.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.KeyboardArrowLeft
import androidx.compose.material.icons.automirrored.outlined.KeyboardArrowRight
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.KeyboardArrowDown
import androidx.compose.material.icons.outlined.KeyboardArrowUp
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExposedDropdownMenuBox
import androidx.compose.material3.ExposedDropdownMenuDefaults
import androidx.compose.material3.FilledTonalIconButton
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.MenuAnchorType
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Slider
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.esp32hud.panel.GameViewClient
import com.esp32hud.panel.NodeItem
import com.esp32hud.panel.PanelRepository
import com.esp32hud.panel.ViewFrame
import kotlinx.coroutines.delay
import kotlin.math.roundToInt

/** 抓點目標：設定項目用 id，節點用 `node:名稱` */
private data class PickChoice(val id: String, val name: String, val label: String, val x: Int, val y: Int)

/** 徽章用的短按鍵：shift+3 → S3、ctrl+q → CQ、numpad3 → N3 */
internal fun shortKey(key: String): String {
    if (key.isBlank()) return "—"
    val mods = mapOf("shift" to "S", "ctrl" to "C", "alt" to "A")
    val parts = key.split('+')
    val base = parts.last().let { if (it.startsWith("numpad")) "N" + it.removePrefix("numpad") else it.uppercase() }
    return parts.dropLast(1).joinToString("") { mods[it] ?: it.take(1).uppercase() } + base
}

private const val ZOOM_SIZE = 64

/** 工具 → 畫面：看遊戲畫面，點一下放大、微調到單一像素，再寫進節點或設定 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ScreenTab(now: Long, target: String, onTarget: (String) -> Unit) {
    val state by PanelRepository.state.collectAsStateWithLifecycle()
    val full by GameViewClient.full.collectAsStateWithLifecycle()
    val zoom by GameViewClient.zoom.collectAsStateWithLifecycle()
    val viewError by GameViewClient.error.collectAsStateWithLifecycle()
    var point by remember { mutableStateOf<Pair<Int, Int>?>(null) }
    var zoomCenter by remember { mutableStateOf<Pair<Int, Int>?>(null) }
    var confirm by remember { mutableStateOf(false) }
    val cfg = state.nodeCfg

    val choices = buildList {
        cfg?.targets?.forEach { add(PickChoice(it.id, it.label, it.label, it.x, it.y)) }
        cfg?.nodes?.forEach {
            add(PickChoice("node:${it.name}", it.label, "${it.label} · 按鍵 ${it.key.ifBlank { "未設定" }}", it.x, it.y))
        }
        state.tactics?.boosts?.forEachIndexed { i, b ->
            val name = "插隊 ${i + 1}"
            add(PickChoice("boost:$i", name, "$name：技能 ${b.skill} 的色塊", b.x, b.y))
        }
    }
    val chosen = choices.firstOrNull { it.id == target }

    // 這頁開著才收畫面；全畫面與放大圖各自續約（放大時主控台會把全畫面放慢）
    DisposableEffect(Unit) {
        GameViewClient.acquire()
        onDispose {
            GameViewClient.release()
            GameViewClient.clearZoom()
            PanelRepository.quietRemote("gview", "0")
        }
    }
    LaunchedEffect(zoomCenter) {
        val z = zoomCenter
        if (z == null) PanelRepository.quietRemote("gview", "3")
        while (true) {
            PanelRepository.quietRemote("gview", GameViewClient.fullArg())
            if (z != null) PanelRepository.quietRemote("gview", "2,${z.first},${z.second},$ZOOM_SIZE")
            delay(3_000)
        }
    }
    var fullscreen by remember { mutableStateOf(false) }

    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = 16.dp)) {
        val ok = RemoteGate(now)
        Spacer(Modifier.height(12.dp))

        val f = full
        Surface(
            color = MaterialTheme.colorScheme.surfaceContainer,
            shape = RoundedCornerShape(12.dp),
            modifier = Modifier.fillMaxWidth(),
        ) {
            if (f == null) {
                Box(Modifier.fillMaxWidth().aspectRatio(16f / 9f), contentAlignment = Alignment.Center) {
                    Text(
                        viewError.ifBlank { if (ok) "等待主控台傳來畫面…" else "連上主控台後會顯示遊戲畫面" },
                        style = MaterialTheme.typography.bodyMedium,
                        color = if (viewError.isBlank()) MaterialTheme.colorScheme.onSurfaceVariant else Flag.Red,
                    )
                }
            } else {
                FrameImage(
                    frame = f,
                    filter = FilterQuality.Low,
                    marks = listOfNotNull(
                        chosen?.let { Mark(it.x, it.y, Flag.Yellow) },
                        point?.let { Mark(it.first, it.second, Flag.Green) },
                    ),
                    onTap = { x, y ->
                        point = x to y
                        zoomCenter = x to y
                    },
                )
            }
        }
        val age = f?.let { ((now - it.atMs) / 1000).coerceAtLeast(0) }
        Text(
            when {
                f == null -> "點畫面上的位置可以放大、精確抓點"
                else -> "桌面 ${f.srcW}×${f.srcH} · ${ageText(age)}" + if (zoomCenter != null) " · 放大中每秒更新 1 次" else ""
            },
            style = MaterialTheme.typography.labelMedium,
            color = if (age != null && age > 5) Flag.Yellow else MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.padding(top = 6.dp),
        )
        FullscreenButton(enabled = f != null) { fullscreen = true }

        val p = point
        if (p != null && zoomCenter != null) {
            SectionTitle("放大微調", trailing = {
                IconButton(onClick = { zoomCenter = null; GameViewClient.clearZoom() }) {
                    Icon(Icons.Outlined.Close, contentDescription = "關閉放大")
                }
            })
            ZoomPanel(zoom, p) { point = it }
        }

        SectionTitle("寫入目標")
        TargetPicker(choices, chosen, onTarget)
        val color = p?.let { (x, y) -> (zoom?.colorAt(x, y) ?: full?.colorAt(x, y)) }
        Row(Modifier.padding(top = 12.dp), verticalAlignment = Alignment.CenterVertically) {
            Box(
                Modifier.size(28.dp)
                    .background(color?.let { Color(it) } ?: Color.Transparent, RoundedCornerShape(6.dp))
                    .border(1.dp, MaterialTheme.colorScheme.outline, RoundedCornerShape(6.dp))
            )
            Text(
                if (p == null) "還沒選位置" else "(${p.first}, ${p.second})" + (color?.let { " · 約 RGB(${red(it)}, ${green(it)}, ${blue(it)})" } ?: ""),
                style = MaterialTheme.typography.bodyMedium,
                fontFamily = FontFamily.Monospace,
                modifier = Modifier.padding(start = 12.dp),
            )
        }
        Text(
            "畫面是壓縮過的，顏色僅供參考；寫入時主控台會讀那一點的真實顏色並存檔（自動備份）。",
            style = MaterialTheme.typography.labelMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.padding(top = 8.dp),
        )
        Button(
            onClick = { confirm = true },
            enabled = ok && p != null && chosen != null,
            modifier = Modifier.fillMaxWidth().padding(top = 12.dp).height(52.dp),
        ) { Text(if (chosen == null) "先選要寫入的目標" else "寫入「${chosen.name}」") }
        if (state.control.msg.isNotBlank()) {
            Text(
                state.control.msg,
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(top = 8.dp),
            )
        }
        Spacer(Modifier.height(24.dp))
    }

    if (fullscreen) {
        val age = full?.let { ((now - it.atMs) / 1000).coerceAtLeast(0) }
        GameViewerDialog(
            frame = full,
            marks = listOfNotNull(
                chosen?.let { Mark(it.x, it.y, Flag.Yellow) },
                point?.let { Mark(it.first, it.second, Flag.Green) },
            ),
            status = point?.let { "已選 (${it.first}, ${it.second}) · ${ageText(age)}" } ?: "點畫面選位置 · ${ageText(age)}",
            onTap = { x, y ->
                point = x to y
                zoomCenter = x to y
            },
            onClose = { fullscreen = false },
        )
    }

    val p = point
    if (confirm && p != null && chosen != null) {
        AlertDialog(
            onDismissRequest = { confirm = false },
            title = { Text("寫入抓點") },
            text = {
                Text("把「${chosen.name}」從 (${chosen.x}, ${chosen.y}) 改到 (${p.first}, ${p.second})？\n主控台會讀這一點的顏色並存進設定檔，存檔前自動備份。")
            },
            confirmButton = {
                TextButton(onClick = {
                    confirm = false
                    PanelRepository.remote("pick", "${chosen.id},${p.first},${p.second}")
                }) { Text("寫入") }
            },
            dismissButton = { TextButton(onClick = { confirm = false }) { Text("取消") } },
        )
    }
}

internal data class Mark(val x: Int, val y: Int, val color: Color)

/** 畫面多久前更新 */
internal fun ageText(age: Long?): String = when (age) {
    null -> "還沒有畫面"
    0L -> "剛更新"
    else -> "$age 秒前"
}

/** 畫面傳送方式：圖片（舊方式）或影片五種畫質 */
@Composable
internal fun ViewQualityRow(selected: Int, onSelect: (Int) -> Unit) {
    val opts = listOf("圖片", "省流量", "一般", "流暢", "高畫質", "超清")
    Text(
        "傳送方式",
        style = MaterialTheme.typography.labelLarge,
        modifier = Modifier.padding(top = 12.dp, bottom = 4.dp),
    )
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        opts.forEachIndexed { i, label ->
            FilterChip(
                selected = selected == i,
                onClick = { onSelect(i) },
                label = { Text(label) },
                modifier = Modifier.heightIn(min = 48.dp),
            )
        }
    }
    Text(
        when (selected) {
            0 -> "每秒約 2 張圖片，最省電，適合只看狀態。"
            1 -> "影片每秒 12 格，約 0.7 Mbps，適合行動網路。"
            3 -> "影片每秒 30 格，約 2.5 Mbps，建議用 Wi-Fi。"
            4 -> "1280 寬、每秒 30 格，約 5 Mbps，文字更清楚。需要內顯路徑（視窗擷取／DXGI），否則維持 960 寬。"
            5 -> "1920 寬、每秒 30 格，約 10 Mbps（畫面大動時更高），全螢幕最清楚。只建議在家裡 Wi-Fi 用，手機較耗電。"
            else -> "影片每秒 20 格，約 1.5 Mbps。"
        },
        style = MaterialTheme.typography.labelMedium,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        modifier = Modifier.padding(top = 4.dp),
    )
}

/** 開橫向全螢幕觀看 */
@Composable
internal fun FullscreenButton(enabled: Boolean, onClick: () -> Unit) {
    OutlinedButton(
        onClick = onClick,
        enabled = enabled,
        modifier = Modifier.fillMaxWidth().padding(top = 8.dp).height(48.dp),
    ) { Text("橫向全螢幕觀看") }
}

/** 顯示一張畫面；點擊回傳桌面座標，並在 marks 的位置畫十字 */
@Composable
internal fun FrameImage(
    frame: ViewFrame,
    filter: FilterQuality,
    marks: List<Mark>,
    onTap: (Int, Int) -> Unit,
    modifier: Modifier = Modifier.fillMaxWidth(),
) {
    val ratio = frame.bitmap.width.toFloat() / frame.bitmap.height.coerceAtLeast(1)
    Box(
        modifier.aspectRatio(ratio).pointerInput(frame.srcLeft, frame.srcTop, frame.srcW, frame.srcH) {
            detectTapGestures { o ->
                val (x, y) = frame.toDesktop(o.x / size.width, o.y / size.height)
                onTap(x, y)
            }
        }
    ) {
        Image(
            bitmap = frame.bitmap.asImageBitmap(),
            contentDescription = "遊戲畫面",
            contentScale = ContentScale.FillBounds,
            filterQuality = filter,
            modifier = Modifier.fillMaxSize(),
        )
        Canvas(Modifier.fillMaxSize()) {
            for (m in marks) {
                val (fx, fy) = frame.fromDesktop(m.x, m.y) ?: continue
                crosshair(Offset(fx * size.width, fy * size.height), m.color, cellPx = size.width / frame.srcW)
            }
        }
    }
}

private fun DrawScope.crosshair(c: Offset, color: Color, cellPx: Float) {
    val gap = maxOf(cellPx, 6f)
    val len = 28f
    val w = 3f
    val shadow = Color.Black.copy(alpha = 0.6f)
    for ((col, sw) in listOf(shadow to w + 3f, color to w)) {
        drawLine(col, Offset(c.x - gap - len, c.y), Offset(c.x - gap, c.y), sw)
        drawLine(col, Offset(c.x + gap, c.y), Offset(c.x + gap + len, c.y), sw)
        drawLine(col, Offset(c.x, c.y - gap - len), Offset(c.x, c.y - gap), sw)
        drawLine(col, Offset(c.x, c.y + gap), Offset(c.x, c.y + gap + len), sw)
    }
    if (cellPx >= 4f) {
        // 放大圖：框出選中的那一個像素
        drawRect(color, Offset(c.x - cellPx / 2, c.y - cellPx / 2), androidx.compose.ui.geometry.Size(cellPx, cellPx), style = androidx.compose.ui.graphics.drawscope.Stroke(2f))
    }
}

@Composable
private fun ZoomPanel(zoom: ViewFrame?, point: Pair<Int, Int>, onPoint: (Pair<Int, Int>) -> Unit) {
    Surface(color = MaterialTheme.colorScheme.surfaceContainer, shape = RoundedCornerShape(12.dp), modifier = Modifier.fillMaxWidth()) {
        if (zoom == null) {
            Box(Modifier.fillMaxWidth().aspectRatio(1f), contentAlignment = Alignment.Center) {
                Text("等待放大畫面…", color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        } else {
            FrameImage(zoom, FilterQuality.None, listOf(Mark(point.first, point.second, Flag.Green)), onTap = { x, y ->
                onPoint(x to y)
            })
        }
    }
    Row(
        Modifier.fillMaxWidth().padding(top = 8.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text("逐格移動", style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.onSurfaceVariant)
        val (x, y) = point
        FilledTonalIconButton(onClick = { onPoint(x - 1 to y) }) { Icon(Icons.AutoMirrored.Outlined.KeyboardArrowLeft, "左移 1 像素") }
        FilledTonalIconButton(onClick = { onPoint(x to y - 1) }) { Icon(Icons.Outlined.KeyboardArrowUp, "上移 1 像素") }
        FilledTonalIconButton(onClick = { onPoint(x to y + 1) }) { Icon(Icons.Outlined.KeyboardArrowDown, "下移 1 像素") }
        FilledTonalIconButton(onClick = { onPoint(x + 1 to y) }) { Icon(Icons.AutoMirrored.Outlined.KeyboardArrowRight, "右移 1 像素") }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun TargetPicker(choices: List<PickChoice>, chosen: PickChoice?, onTarget: (String) -> Unit) {
    var open by remember { mutableStateOf(false) }
    ExposedDropdownMenuBox(expanded = open, onExpandedChange = { open = it }) {
        OutlinedTextField(
            value = chosen?.label ?: "",
            onValueChange = {},
            readOnly = true,
            placeholder = { Text("選擇節點或設定項目") },
            supportingText = chosen?.let { { Text("目前位置 (${it.x}, ${it.y})，畫面上的黃色十字") } },
            trailingIcon = { ExposedDropdownMenuDefaults.TrailingIcon(expanded = open) },
            modifier = Modifier.fillMaxWidth().menuAnchor(MenuAnchorType.PrimaryNotEditable),
        )
        ExposedDropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            if (choices.isEmpty()) {
                DropdownMenuItem(text = { Text("主控台還沒傳來節點清單") }, onClick = { open = false }, enabled = false)
            }
            choices.forEach { c ->
                DropdownMenuItem(
                    text = { Text(c.label) },
                    onClick = {
                        onTarget(c.id)
                        open = false
                    },
                )
            }
        }
    }
}

private fun red(c: Int) = (c shr 16) and 0xFF
private fun green(c: Int) = (c shr 8) and 0xFF
private fun blue(c: Int) = c and 0xFF

/** 工具 → 按鍵：目前角色每個採色節點要按的鍵、開關與容差 */
@Composable
fun KeysTab(now: Long, onPick: (String) -> Unit) {
    val state by PanelRepository.state.collectAsStateWithLifecycle()
    val cfg = state.nodeCfg
    var editing by remember { mutableStateOf<NodeItem?>(null) }

    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState())) {
        Column(Modifier.padding(horizontal = 16.dp)) {
            val ok = RemoteGate(now)
            if (cfg == null) {
                Text(
                    if (ok) "等待主控台傳來節點清單…（主控台需要 1.4 以上）" else "",
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(top = 16.dp),
                )
            } else {
                Text(
                    "${cfg.profile} · ${cfg.cls} / ${cfg.spec}",
                    style = MaterialTheme.typography.titleMedium,
                    modifier = Modifier.padding(top = 16.dp),
                )
                Text(
                    "這裡的按鍵是 ESP32 要按的鍵，遊戲裡的快捷列綁定要對得上。改動會直接存進設定檔（自動備份）。" +
                        if (cfg.combatRunning) "\n戰鬥循環執行中：停止後重新啟動才會生效。" else "",
                    style = MaterialTheme.typography.labelMedium,
                    color = if (cfg.combatRunning) Flag.Yellow else MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(top = 4.dp),
                )
            }
        }
        if (cfg != null) {
            val groups = listOf("技能節點" to cfg.nodes.filter { !it.shared }, "職業共用節點" to cfg.nodes.filter { it.shared })
            for ((title, list) in groups) {
                if (list.isEmpty()) continue
                SectionTitle(title, Modifier.padding(horizontal = 16.dp))
                list.forEachIndexed { i, n ->
                    if (i > 0) HorizontalDivider(Modifier.padding(start = 72.dp))
                    NodeRow(n, onClick = { editing = n }) { on ->
                        PanelRepository.remote("node_set", org.json.JSONObject().put("n", n.name).put("en", on).toString())
                    }
                }
            }
        }
        Spacer(Modifier.height(24.dp))
    }

    editing?.let { n ->
        NodeEditDialog(
            n,
            onDismiss = { editing = null },
            onPick = {
                editing = null
                onPick("node:${n.name}")
            },
            onSave = { key, tol ->
                editing = null
                val o = org.json.JSONObject().put("n", n.name)
                if (key != n.key) o.put("key", key)
                if (tol != n.tolerance) o.put("tol", tol)
                if (o.length() > 1) PanelRepository.remote("node_set", o.toString())
            },
        )
    }
}

@Composable
private fun NodeRow(n: NodeItem, onClick: () -> Unit, onToggle: (Boolean) -> Unit) {
    ListItem(
        leadingContent = {
            Box(
                Modifier.size(40.dp)
                    .background(Color(n.r, n.g, n.b), RoundedCornerShape(8.dp))
                    .border(1.dp, MaterialTheme.colorScheme.outline, RoundedCornerShape(8.dp)),
                contentAlignment = Alignment.Center,
            ) {
                Text(
                    shortKey(n.key),
                    style = MaterialTheme.typography.labelMedium,
                    color = if ((n.r * 299 + n.g * 587 + n.b * 114) / 1000 > 140) Color.Black else Color.White,
                )
            }
        },
        headlineContent = { Text(n.label) },
        supportingContent = {
            Text(
                "${n.key.ifBlank { "未設定按鍵" }} · (${n.x}, ${n.y}) · ±${n.tolerance}",
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        },
        trailingContent = { Switch(checked = n.enabled, onCheckedChange = onToggle) },
        colors = ListItemDefaults.colors(containerColor = Color.Transparent),
        modifier = Modifier.clickable(onClick = onClick),
    )
}

@Composable
private fun NodeEditDialog(
    n: NodeItem,
    onDismiss: () -> Unit,
    onPick: () -> Unit,
    onSave: (String, Int) -> Unit,
) {
    var key by remember(n.name) { mutableStateOf(n.key) }
    var tol by remember(n.name) { mutableFloatStateOf(n.tolerance.toFloat()) }
    val keyOk = key.isNotBlank() && key.length <= 24
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(n.label) },
        text = {
            Column {
                OutlinedTextField(
                    value = key,
                    onValueChange = { key = it.trim().lowercase() },
                    label = { Text("ESP32 要按的鍵") },
                    supportingText = { Text("例：1、shift+2、ctrl+q、f5、numpad3") },
                    singleLine = true,
                    isError = !keyOk,
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Ascii),
                    modifier = Modifier.fillMaxWidth(),
                )
                Text(
                    "顏色容差 ${tol.roundToInt()}",
                    style = MaterialTheme.typography.labelLarge,
                    modifier = Modifier.padding(top = 12.dp),
                )
                Slider(value = tol, onValueChange = { tol = it }, valueRange = 0f..80f)
                Text(
                    "容差越大越容易判定為亮起，太大會誤判。",
                    style = MaterialTheme.typography.labelMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                OutlinedButton(onClick = onPick, modifier = Modifier.fillMaxWidth().padding(top = 12.dp)) {
                    Text("在遊戲畫面上重新抓點")
                }
            }
        },
        confirmButton = {
            TextButton(onClick = { onSave(key, tol.roundToInt()) }, enabled = keyOk) { Text("儲存") }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text("取消") } },
    )
}
