package com.esp32hud.panel.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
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
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.pointer.PointerInputScope
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.esp32hud.panel.Gamepad
import com.esp32hud.panel.PadButton
import com.esp32hud.panel.PanelRepository
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlin.math.roundToInt

private val PAD = 150.dp
private val KNOB = 56.dp
private val BTN = 64.dp
private val Idle = Color.White.copy(alpha = 0.22f)
private val Pressed = Color.White.copy(alpha = 0.5f)
private val Edge = Color.White.copy(alpha = 0.55f)

/** 送給主控台的序號，跨畫面保留（主控台會丟掉比上一筆舊的） */
private object PadSeq {
    var n = (System.currentTimeMillis() / 1000 % 100_000).toInt()
    fun next(): Int = ++n
}

/** 按住期間持續回報位置的觸控：down／move 給 (x, y) 像素，放開或取消給 null */
private suspend fun PointerInputScope.trackPointer(onMove: (Offset?) -> Unit) {
    awaitEachGesture {
        val down = awaitFirstDown(requireUnconsumed = false)
        onMove(down.position)
        down.consume()
        while (true) {
            val ev = awaitPointerEvent()
            val c = ev.changes.firstOrNull { it.id == down.id } ?: break
            if (!c.pressed) break
            onMove(c.position)
            c.consume()
        }
        onMove(null)
    }
}

/**
 * 全螢幕畫面上的虛擬搖桿：左下十字鍵（W/S 前後、Q/E 平移）、右下類比搖桿（按住右鍵拖曳轉鏡頭）、自訂按鍵。
 * 編輯模式可拖曳按鍵、點按鍵改名稱與對應鍵、新增刪除，並設定是否顯示搖桿與鏡頭靈敏度。
 */
@Composable
internal fun GamepadOverlay(editing: Boolean, onEditDone: () -> Unit) {
    val prefs by PanelRepository.prefs.collectAsStateWithLifecycle()
    var buttons by remember { mutableStateOf(Gamepad.decodeButtons(prefs.padButtons)) }
    var dpad by remember { mutableStateOf(emptySet<Char>()) }
    var moveX by remember { mutableFloatStateOf(0f) }
    var moveY by remember { mutableFloatStateOf(0f) }
    var moveOn by remember { mutableStateOf(false) }
    var stickX by remember { mutableFloatStateOf(0f) }
    var stickY by remember { mutableFloatStateOf(0f) }
    var stickOn by remember { mutableStateOf(false) }
    var held by remember { mutableStateOf(emptySet<Int>()) }
    var editTarget by remember { mutableStateOf<PadButton?>(null) }
    val sticks = prefs.padSticks
    val sens by rememberUpdatedState(prefs.padSens)
    val turnSens by rememberUpdatedState(prefs.padTurn)
    val moveMode by rememberUpdatedState(prefs.padMove)
    val alwaysRun by rememberUpdatedState(prefs.padRun)
    val editingNow by rememberUpdatedState(editing)
    val buttonsNow by rememberUpdatedState(buttons)

    fun save(list: List<PadButton>) {
        buttons = list
        PanelRepository.updatePrefs { it.copy(padButtons = Gamepad.encodeButtons(list)) }
    }

    // 每 33 ms 回報一次狀態；全部放開後再補送 3 次，確保主控台收到「放開」
    LaunchedEffect(Unit) {
        var fx = 0f
        var fy = 0f
        var idleSent = 0
        // 右鍵等真的要轉動才按下、手指放開才放：避免「按一下右鍵」誤點到 NPC 或物品
        var rmbLatched = false
        while (isActive) {
            val live = !editingNow
            val xpadMode = moveMode == 2
            val (moveKeys, turn) = when {
                !live || !moveOn -> emptySet<Char>() to 0f
                moveMode == 0 -> Gamepad.steer(moveX, moveY)
                moveMode == 1 -> Gamepad.dpadKeys(moveX, moveY) to 0f
                else -> emptySet<Char>() to 0f
            }
            val dirKeys = if (moveMode == 3) dpad else moveKeys
            val keys = if (live) dirKeys + buttonsNow.filter { it.id in held }.map { it.key } else emptySet()
            // 手把模式：兩支搖桿都直接當 Xbox 手把，不用滑鼠
            val camDx = if (live && stickOn && !xpadMode) Gamepad.stickSpeed(stickX, sens) else 0f
            val camDy = if (live && stickOn && !xpadMode) Gamepad.stickSpeed(stickY, sens) else 0f
            val turnDx = Gamepad.stickSpeed(turn, turnSens)
            val (walkX, walkY) = if (alwaysRun) Gamepad.fullPush(moveX, moveY) else moveX to moveY
            val xpad = if (xpadMode && live) intArrayOf(
                if (moveOn) Gamepad.xpadAxis(walkX) else 0,
                if (moveOn) Gamepad.xpadAxis(walkY, up = true) else 0,
                if (stickOn) Gamepad.xpadAxis(stickX) else 0,
                if (stickOn) Gamepad.xpadAxis(stickY, up = true) else 0,
            ) else null
            val touching = live && !xpadMode && (stickOn || (moveMode == 0 && moveOn))
            if (!touching) rmbLatched = false
            else if (camDx != 0f || camDy != 0f || turnDx != 0f) rmbLatched = true
            val rmb = rmbLatched
            fx += if (rmb) camDx + turnDx else 0f
            fy += if (rmb) camDy else 0f
            val dx = fx.toInt()
            val dy = fy.toInt()
            fx -= dx
            fy -= dy
            val idle = keys.isEmpty() && !rmb && (xpad == null || xpad.all { it == 0 })
            if (!idle || idleSent < 3) {
                PanelRepository.quietRemote("pad", Gamepad.encodeState(PadSeq.next(), keys, rmb, dx, dy, xpad))
                idleSent = if (idle) idleSent + 1 else 0
            }
            delay(33)
        }
    }
    DisposableEffect(Unit) {
        onDispose {
            repeat(3) { PanelRepository.quietRemote("pad", Gamepad.encodeState(PadSeq.next(), emptySet(), false, 0, 0)) }
        }
    }

    BoxWithConstraints(Modifier.fillMaxSize()) {
        val density = LocalDensity.current
        val wPx = constraints.maxWidth.toFloat()
        val hPx = constraints.maxHeight.toFloat()
        if (sticks && prefs.padMove != 3) {
            AnalogStick(
                x = moveX,
                y = moveY,
                on = moveOn,
                editing = editing,
                desc = "移動搖桿",
                modifier = Modifier.align(Alignment.BottomStart).safeDrawingPadding().padding(start = 28.dp, bottom = 24.dp),
            ) { on, x, y ->
                moveOn = on
                moveX = x
                moveY = y
            }
        }
        if (sticks && prefs.padMove == 3) {
            // 十字鍵
            Box(
                Modifier
                    .align(Alignment.BottomStart)
                    .safeDrawingPadding()
                    .padding(start = 28.dp, bottom = 24.dp)
                    .size(PAD)
                    .semantics { contentDescription = "十字鍵：上下前後、左右平移" }
                    .pointerInput(editing) {
                        if (editing) return@pointerInput
                        trackPointer { p ->
                            dpad = if (p == null) {
                                emptySet()
                            } else {
                                val r = size.width / 2f
                                Gamepad.dpadKeys((p.x - r) / r, (p.y - r) / r)
                            }
                        }
                    },
            ) {
                Canvas(Modifier.fillMaxSize()) {
                    val r = size.minDimension / 2f
                    val arm = r * 0.36f
                    val c = Offset(r, r)
                    fun seg(key: Char, tl: Offset, w: Float, h: Float) {
                        drawRoundRect(
                            color = if (key in dpad) Pressed else Idle,
                            topLeft = tl,
                            size = androidx.compose.ui.geometry.Size(w, h),
                            cornerRadius = androidx.compose.ui.geometry.CornerRadius(10f, 10f),
                        )
                    }
                    seg('w', Offset(c.x - arm, 0f), arm * 2, r - arm)
                    seg('s', Offset(c.x - arm, r + arm), arm * 2, r - arm)
                    seg('q', Offset(0f, c.y - arm), r - arm, arm * 2)
                    seg('e', Offset(r + arm, c.y - arm), r - arm, arm * 2)
                    drawCircle(Idle, radius = arm * 0.9f, center = c)
                }
            }
        }
        if (sticks) {
            // 鏡頭搖桿
            Box(
                Modifier
                    .align(Alignment.BottomEnd)
                    .safeDrawingPadding()
                    .padding(end = 28.dp, bottom = 24.dp)
                    .size(PAD)
                    .semantics { contentDescription = "鏡頭搖桿：按住拖曳轉動畫面" }
                    .pointerInput(editing) {
                        if (editing) return@pointerInput
                        trackPointer { p ->
                            if (p == null) {
                                stickOn = false
                                stickX = 0f
                                stickY = 0f
                            } else {
                                val r = size.width / 2f
                                stickOn = true
                                stickX = ((p.x - r) / r).coerceIn(-1f, 1f)
                                stickY = ((p.y - r) / r).coerceIn(-1f, 1f)
                            }
                        }
                    },
            ) {
                Canvas(Modifier.fillMaxSize()) {
                    val r = size.minDimension / 2f
                    drawCircle(Idle, radius = r, center = Offset(r, r))
                    drawCircle(Edge, radius = r, center = Offset(r, r), style = Stroke(width = 3f))
                    val knob = with(density) { KNOB.toPx() } / 2f
                    val reach = r - knob
                    drawCircle(
                        if (stickOn) Pressed else Edge,
                        radius = knob,
                        center = Offset(r + stickX * reach, r + stickY * reach),
                    )
                }
            }
        }

        // 自訂按鍵
        val btnPx = with(density) { BTN.toPx() }
        buttons.forEach { b ->
            val down = b.id in held && !editing
            Box(
                Modifier
                    .offset { IntOffset((b.x * wPx - btnPx / 2).roundToInt(), (b.y * hPx - btnPx / 2).roundToInt()) }
                    .size(BTN)
                    .background(if (down) Pressed else Idle, CircleShape)
                    .border(if (editing) 3.dp else 1.dp, if (editing) MaterialTheme.colorScheme.primary else Edge, CircleShape)
                    .semantics { contentDescription = "${b.label}：${Gamepad.keyLabel(b.key)}" }
                    .then(
                        if (editing) {
                            Modifier
                                .pointerInput(b.id, "tap") { detectTapGestures(onTap = { editTarget = b }) }
                                .pointerInput(b.id, "drag") {
                                    var cur = b
                                    detectDragGestures(
                                        onDragStart = { cur = buttons.firstOrNull { it.id == b.id } ?: b },
                                        onDragEnd = { save(buttons) },
                                    ) { change, drag ->
                                        change.consume()
                                        cur = cur.copy(
                                            x = (cur.x + drag.x / wPx).coerceIn(0.03f, 0.97f),
                                            y = (cur.y + drag.y / hPx).coerceIn(0.05f, 0.95f),
                                        )
                                        buttons = buttons.map { if (it.id == b.id) cur else it }
                                    }
                                }
                        } else {
                            Modifier.pointerInput(b.id) {
                                trackPointer { p -> held = if (p == null) held - b.id else held + b.id }
                            }
                        },
                    ),
                contentAlignment = Alignment.Center,
            ) {
                Text(b.label, color = Color.White, style = MaterialTheme.typography.titleMedium)
            }
        }

        if (editing) {
            PadEditPanel(
                sticks = sticks,
                sens = prefs.padSens,
                onSticks = { v -> PanelRepository.updatePrefs { it.copy(padSticks = v) } },
                onSens = { v -> PanelRepository.updatePrefs { it.copy(padSens = v) } },
                move = prefs.padMove,
                turn = prefs.padTurn,
                onMove = { v -> PanelRepository.updatePrefs { it.copy(padMove = v) } },
                onTurn = { v -> PanelRepository.updatePrefs { it.copy(padTurn = v) } },
                run = prefs.padRun,
                onRun = { v -> PanelRepository.updatePrefs { it.copy(padRun = v) } },
                onAdd = {
                    val id = (buttons.maxOfOrNull { it.id } ?: 0) + 1
                    val nb = PadButton(id, "鍵$id", '4', 0.5f, 0.5f)
                    save(buttons + nb)
                    editTarget = nb
                },
                onReset = { save(Gamepad.DEFAULT_BUTTONS) },
                onDone = onEditDone,
                modifier = Modifier.align(Alignment.TopStart),
            )
        }
    }

    editTarget?.let { t ->
        PadButtonDialog(
            button = t,
            onSave = { nb -> save(buttons.map { if (it.id == nb.id) nb else it }); editTarget = null },
            onDelete = { save(buttons.filter { it.id != t.id }); editTarget = null },
            onDismiss = { editTarget = null },
        )
    }
}

@Composable
private fun PadEditPanel(
    sticks: Boolean,
    sens: Int,
    onSticks: (Boolean) -> Unit,
    onSens: (Int) -> Unit,
    move: Int,
    turn: Int,
    onMove: (Int) -> Unit,
    onTurn: (Int) -> Unit,
    run: Boolean,
    onRun: (Boolean) -> Unit,
    onAdd: () -> Unit,
    onReset: () -> Unit,
    onDone: () -> Unit,
    modifier: Modifier,
) {
    var s by remember(sens) { mutableFloatStateOf(sens.toFloat()) }
    var t by remember(turn) { mutableFloatStateOf(turn.toFloat()) }
    Surface(
        modifier = modifier.safeDrawingPadding().padding(8.dp).width(300.dp),
        shape = RoundedCornerShape(12.dp),
        color = MaterialTheme.colorScheme.surface.copy(alpha = 0.92f),
    ) {
        Column(
            // 橫向時螢幕不高，內容放不下要能捲動
            Modifier.verticalScroll(rememberScrollState()).padding(12.dp),
            verticalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            Text("編輯按鍵", style = MaterialTheme.typography.titleMedium)
            Text(
                "拖曳按鍵改位置，點一下改名稱與對應的鍵。",
                style = MaterialTheme.typography.labelMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text("顯示十字鍵與搖桿", Modifier.weight(1f))
                Switch(checked = sticks, onCheckedChange = onSticks)
            }
            Text("左手移動方式", style = MaterialTheme.typography.labelLarge)
            val modes = listOf("轉向", "平移", "手把", "十字鍵")
            SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
                modes.forEachIndexed { i, label ->
                    SegmentedButton(
                        selected = move == i,
                        onClick = { onMove(i) },
                        shape = SegmentedButtonDefaults.itemShape(i, modes.size),
                    ) { Text(label, maxLines = 1, softWrap = false) }
                }
            }
            Text(
                when (move) {
                    0 -> "往前推跑步，左右偏邊跑邊轉彎。"
                    1 -> "左右推橫著走（Q/E），用右邊鏡頭搖桿轉身。"
                    2 -> "ESP32 模擬 Xbox 手把，真正類比移動。需要新韌體，魔獸要開啟手把支援（配合手機會自動開）。"
                    else -> "W/S 前後、Q/E 平移。"
                },
                style = MaterialTheme.typography.labelMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            if (move == 2) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) {
                        Text("一推就快跑")
                        Text(
                            if (run) "搖桿一離開中心就全速跑。" else "推越多走越快，輕推是慢走。",
                            style = MaterialTheme.typography.labelMedium,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                    Switch(checked = run, onCheckedChange = onRun)
                }
            }
            if (move == 0) {
                Text("轉向速度 ${t.roundToInt()}", style = MaterialTheme.typography.labelLarge)
                Slider(value = t, onValueChange = { t = it }, onValueChangeFinished = { onTurn(t.roundToInt()) }, valueRange = 1f..100f)
            }
            Text("鏡頭轉動速度 ${s.roundToInt()}", style = MaterialTheme.typography.labelLarge)
            Slider(value = s, onValueChange = { s = it }, onValueChangeFinished = { onSens(s.roundToInt()) }, valueRange = 1f..100f)
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                FilledTonalButton(onClick = onAdd) { Text("新增按鍵") }
                OutlinedButton(onClick = onReset) { Text("還原預設") }
            }
            Button(onClick = onDone) { Text("完成") }
        }
    }
}

@Composable
private fun PadButtonDialog(button: PadButton, onSave: (PadButton) -> Unit, onDelete: () -> Unit, onDismiss: () -> Unit) {
    var label by remember { mutableStateOf(button.label) }
    var key by remember { mutableStateOf(if (button.key == '_') "空白" else button.key.toString()) }
    val k = Gamepad.normalizeKey(key)
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("設定按鍵") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedTextField(value = label, onValueChange = { label = it.take(6) }, label = { Text("顯示名稱") }, singleLine = true)
                OutlinedTextField(
                    value = key,
                    onValueChange = { key = it.take(4) },
                    label = { Text("對應的鍵") },
                    singleLine = true,
                    isError = k == null,
                    supportingText = {
                        Text(if (k == null) "請輸入一個英文字母或數字，空白鍵請輸入「空白」" else "按下時送出：${Gamepad.keyLabel(k)}，按住就一直按著")
                    },
                )
            }
        },
        confirmButton = {
            TextButton(enabled = k != null, onClick = {
                val kk = k ?: return@TextButton
                onSave(button.copy(label = label.ifBlank { Gamepad.keyLabel(kk) }, key = kk))
            }) { Text("儲存") }
        },
        dismissButton = {
            Row {
                TextButton(onClick = onDelete) { Text("刪除", color = MaterialTheme.colorScheme.error) }
                TextButton(onClick = onDismiss) { Text("取消") }
            }
        },
    )
}

/** 類比搖桿：回報 (按著, x, y)，x、y 為 -1~1 */
@Composable
private fun AnalogStick(
    x: Float,
    y: Float,
    on: Boolean,
    editing: Boolean,
    desc: String,
    modifier: Modifier,
    onChange: (Boolean, Float, Float) -> Unit,
) {
    val density = LocalDensity.current
    Box(
        modifier
            .size(PAD)
            .semantics { contentDescription = desc }
            .pointerInput(editing) {
                if (editing) return@pointerInput
                trackPointer { p ->
                    if (p == null) {
                        onChange(false, 0f, 0f)
                    } else {
                        val r = size.width / 2f
                        onChange(true, ((p.x - r) / r).coerceIn(-1f, 1f), ((p.y - r) / r).coerceIn(-1f, 1f))
                    }
                }
            },
    ) {
        Canvas(Modifier.fillMaxSize()) {
            val r = size.minDimension / 2f
            drawCircle(Idle, radius = r, center = Offset(r, r))
            drawCircle(Edge, radius = r, center = Offset(r, r), style = Stroke(width = 3f))
            val knob = with(density) { KNOB.toPx() } / 2f
            val reach = r - knob
            drawCircle(if (on) Pressed else Edge, radius = knob, center = Offset(r + x * reach, r + y * reach))
        }
    }
}
