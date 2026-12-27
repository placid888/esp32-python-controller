package com.esp32hud.panel.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.itemsIndexed
import androidx.compose.foundation.lazy.grid.rememberLazyGridState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.ArrowBack
import androidx.compose.material.icons.automirrored.outlined.List
import androidx.compose.material.icons.automirrored.outlined.MenuBook
import androidx.compose.material.icons.automirrored.outlined.Undo
import androidx.compose.material.icons.filled.Star
import androidx.compose.material.icons.outlined.*
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.FilledTonalIconButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.PrimaryTabRow
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.SwitchDefaults
import androidx.compose.material3.Tab
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.toggleableState
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.esp32hud.panel.Hit
import com.esp32hud.panel.PanelCell
import com.esp32hud.panel.PanelPage
import com.esp32hud.panel.PanelPast
import com.esp32hud.panel.PanelRepository
import kotlinx.coroutines.delay

/**
 * 控制台：和 S31 上同一份頁面，主控台有什麼設定這裡就有什麼，不用切出遊戲。
 * 頁面由主控台算好送來，手機只負責畫和回報按了哪一格。
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun PanelScreen(now: Long) {
    val state by PanelRepository.state.collectAsStateWithLifecycle()
    val alive = state.linkAlive(now)
    val page = state.panel
    // 按過之後問快一點，馬上看到結果
    var kick by remember { mutableIntStateOf(0) }
    var waited by remember { mutableStateOf(false) }
    var quests by rememberSaveable { mutableStateOf(false) }
    var reading by rememberSaveable { mutableLongStateOf(0L) }
    var trades by rememberSaveable { mutableStateOf(false) }
    // 橫向全螢幕，版面和 S31 一樣
    var wall by rememberSaveable { mutableStateOf(false) }
    val prefs by PanelRepository.prefs.collectAsStateWithLifecycle()
    val stop by PanelRepository.stop.collectAsStateWithLifecycle()
    val ask = { arg: String -> if (PanelRepository.prefs.value.panelFollow) PanelPage.follow(arg) else arg }

    LaunchedEffect(alive, kick, prefs.panelFollow) {
        var n = 0
        while (alive) {
            PanelRepository.quietRemote("panel", ask(PanelPage.poll(PanelRepository.state.value.panel?.hash.orEmpty())))
            delay(if (n < 6) 150 else 400)
            if (++n > 12) waited = true
        }
    }
    val send = { arg: String ->
        PanelRepository.remote("panel", ask(arg))
        kick++
        Unit
    }

    val tap = { c: PanelCell, step: Int ->
        when (c.kind) {
            "quest" -> reading = c.quest
            "guide" -> quests = true
            else -> send(PanelPage.tap(c, step))
        }
    }

    if (wall && page != null) {
        LandscapeDialog(onClose = { wall = false }) {
            if (reading != 0L || quests) {
                Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) {
                    if (reading != 0L) {
                        QuestReader(reading, alive, showing = reading == state.quests?.now, canShow = alive, onOpen = { reading = it }, onBack = { reading = 0L })
                    } else {
                        BackHandler { quests = false }
                        Column(Modifier.fillMaxSize()) {
                            BackRow("任務攻略") { quests = false }
                            QuestTab(now)
                        }
                    }
                }
            } else {
                BackHandler(enabled = page.deep) { send(PanelPage.back()) }
                WallScreen(
                    page,
                    enabled = alive,
                    stop = stop,
                    onTab = { send(PanelPage.openTab(it)) },
                    onTap = tap,
                    onStop = { PanelRepository.emergencyStop() },
                    onLeave = { wall = false },
                )
            }
        }
        return
    }

    if (reading != 0L) {
        QuestReader(
            id = reading,
            alive = alive,
            showing = reading == state.quests?.now,
            canShow = alive,
            onOpen = { reading = it },
            onBack = { reading = 0L },
        )
        return
    }
    if (quests) {
        BackHandler { quests = false }
        Column(Modifier.fillMaxSize()) {
            BackRow("任務攻略") { quests = false }
            QuestTab(now)
        }
        return
    }
    if (trades) {
        BackHandler { trades = false }
        TradeTab(now, onLeave = { trades = false })
        return
    }

    Column(Modifier.fillMaxSize()) {
        if (!alive || !state.control.known || !state.control.allowed) {
            Column(Modifier.padding(horizontal = 16.dp)) {
                RemoteGate(now)
                if (!alive) {
                    FilledTonalButton(onClick = { trades = true }, modifier = Modifier.padding(top = 12.dp).heightIn(min = 48.dp)) {
                        Text("不用電腦：查練專業和材料")
                    }
                }
            }
            if (page == null) return@Column
        }
        if (page == null) {
            EmptyNote(
                if (waited) "這版主控台還沒有手機控制台，請更新電腦上的主控台。" else "正在拿控制台的內容…",
                Modifier.padding(16.dp),
            )
            return@Column
        }
        BackHandler(enabled = page.deep) { send(PanelPage.back()) }
        val at = page.tabs.indexOfFirst { it.second == page.root }
        // 名稱都是兩個字，平分寬度就全部看得到，不用左右滑
        PrimaryTabRow(selectedTabIndex = at.coerceAtLeast(0), containerColor = MaterialTheme.colorScheme.background) {
            page.tabs.forEachIndexed { i, (name, id) ->
                Tab(
                    selected = i == at,
                    onClick = { send(PanelPage.openTab(id)) },
                    modifier = Modifier.height(48.dp),
                    unselectedContentColor = MaterialTheme.colorScheme.onSurfaceVariant,
                ) { Text(name, style = MaterialTheme.typography.labelLarge, maxLines = 1, softWrap = false) }
            }
        }
        BoxWithConstraints(Modifier.fillMaxSize()) {
            val keys = page.cells.any { it.cols > 3 }
            val columns = (maxWidth / (if (keys) 76.dp else 168.dp)).toInt().coerceIn(if (keys) 4 else 2, 12)
            // 返回用左上角的箭頭，不再佔一格
            val cells = page.cells.filterNot { page.deep && it.kind == "back" && it.label == "返回" }
            val spans = PanelPage.spans(cells, columns)
            val grid = rememberLazyGridState()
            LaunchedEffect(page.page) { grid.scrollToItem(0) }
            LazyVerticalGrid(
                columns = GridCells.Fixed(columns),
                state = grid,
                contentPadding = PaddingValues(16.dp),
                horizontalArrangement = Arrangement.spacedBy(10.dp),
                verticalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                item(span = { GridItemSpan(maxLineSpan) }) {
                    PageTop(page, onLost = { send(PanelPage.openTab(page.lostPage)) }, onBack = { send(PanelPage.back()) }, onWall = { wall = true })
                }
                itemsIndexed(cells, span = { i, _ -> GridItemSpan(spans[i].coerceAtMost(maxLineSpan)) }) { i, c ->
                    PanelTile(c, full = spans[i] >= columns, enabled = alive && c.tappable) { step -> tap(c, step) }
                }
            }
        }
    }
}

@Composable
private fun BackRow(title: String, onBack: () -> Unit) {
    Row(Modifier.fillMaxWidth().padding(horizontal = 4.dp), verticalAlignment = Alignment.CenterVertically) {
        IconButton(onClick = onBack) { Icon(Icons.AutoMirrored.Outlined.ArrowBack, contentDescription = "返回") }
        Text(title, style = MaterialTheme.typography.titleLarge)
    }
}

/** 頁面最上面：警告、標題、一行說明，和這一頁自己的內容 */
@Composable
private fun PageTop(p: PanelPage, onLost: () -> Unit, onBack: () -> Unit, onWall: () -> Unit) {
    Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
        if (p.lostPage != 0) {
            Surface(onClick = onLost, color = Color(0xFFB91C1C), contentColor = Color.White, shape = RoundedCornerShape(14.dp)) {
                Row(Modifier.fillMaxWidth().padding(14.dp), verticalAlignment = Alignment.CenterVertically) {
                    Icon(Icons.Outlined.WarningAmber, contentDescription = null, Modifier.size(28.dp))
                    Spacer(Modifier.width(12.dp))
                    Column {
                        Text("抓不到遊戲色塊，已停止送按鍵", style = MaterialTheme.typography.titleMedium)
                        Text("按這裡重新抓座標", style = MaterialTheme.typography.bodyMedium)
                    }
                }
            }
        }
        Row(verticalAlignment = Alignment.CenterVertically) {
            if (p.deep) {
                IconButton(onClick = onBack) { Icon(Icons.AutoMirrored.Outlined.ArrowBack, contentDescription = "返回") }
                Spacer(Modifier.width(4.dp))
            }
            Column(Modifier.weight(1f)) {
                if (p.head.isNotBlank()) {
                    Text(
                        p.head,
                        style = MaterialTheme.typography.headlineSmall,
                        color = when {
                            p.good -> Flag.Green
                            p.warn -> Flag.Yellow
                            else -> MaterialTheme.colorScheme.onSurface
                        },
                    )
                }
                if (p.line.isNotBlank()) {
                    Text(
                        p.line,
                        style = MaterialTheme.typography.bodyMedium,
                        color = if (p.warn) Flag.Yellow else MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
            if (!p.deep) {
                FilledTonalButton(onClick = onWall, contentPadding = PaddingValues(horizontal = 14.dp), modifier = Modifier.padding(start = 8.dp).heightIn(min = 48.dp)) {
                    Icon(Icons.Outlined.Fullscreen, contentDescription = null, Modifier.size(20.dp))
                    Spacer(Modifier.width(6.dp))
                    Text("橫向")
                }
            }
        }
        if (p.stats.isNotEmpty()) Stats(p)
        if (p.skill.isNotBlank()) Fight(p)
        if (p.best.isNotBlank()) {
            Column {
                Text("最痛的一下", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                SkillName(p.best, p.hit, MaterialTheme.typography.titleLarge)
            }
        }
        p.rows.forEach { r ->
            Column {
                Row {
                    SkillName(r.name, r.hit, MaterialTheme.typography.titleSmall, Modifier.weight(1f), r.ink ?: MaterialTheme.colorScheme.onSurface)
                    Text(r.text, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                Spacer(Modifier.height(4.dp))
                Meter(r.part, hitColor(r.hit) ?: Flag.Blue)
            }
        }
        if (p.text.isNotBlank()) {
            Text(p.text, style = MaterialTheme.typography.bodyLarge, modifier = Modifier.padding(bottom = 6.dp))
        }
        p.tips.forEach {
            Row {
                Icon(Icons.Outlined.Info, contentDescription = null, Modifier.padding(top = 1.dp).size(18.dp), tint = Flag.Yellow)
                Spacer(Modifier.width(8.dp))
                Text(it, style = MaterialTheme.typography.bodyMedium)
            }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Stats(p: PanelPage) {
    FlowRow(horizontalArrangement = Arrangement.spacedBy(16.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        p.stats.forEach { s ->
            Row(verticalAlignment = Alignment.CenterVertically) {
                // 0 是金錢，主控台那邊畫的是金幣
                val tint = if (s.warn || s.icon == 0) Flag.Yellow else MaterialTheme.colorScheme.primary
                Icon(panelIcon(s.icon) ?: Icons.Outlined.Paid, contentDescription = null, Modifier.size(18.dp), tint = tint)
                Spacer(Modifier.width(6.dp))
                Text(s.text, style = MaterialTheme.typography.titleSmall, color = if (s.warn) Flag.Yellow else MaterialTheme.colorScheme.onSurface)
            }
        }
    }
    p.xp?.let { Meter(it / 100f, Flag.Blue, Modifier.padding(top = 2.dp), height = 6.dp) }
}

@Composable
private fun Fight(p: PanelPage) {
    Surface(color = MaterialTheme.colorScheme.surfaceContainer, shape = RoundedCornerShape(16.dp)) {
        Column(Modifier.fillMaxWidth().padding(16.dp)) {
            Row {
                Text(p.label, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                HitWord(p.hit)
            }
            SkillName(p.skill, p.hit, MaterialTheme.typography.headlineMedium, tint = p.ink)
            if (p.recent.isNotEmpty()) SkillChips(p.recent, Modifier.padding(top = 10.dp))
            Row(Modifier.padding(top = 12.dp), horizontalArrangement = Arrangement.spacedBy(28.dp)) {
                p.info.forEach { (k, v) ->
                    Column {
                        Text(k, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        Text(v, style = MaterialTheme.typography.titleLarge)
                    }
                }
            }
        }
    }
}

/** 大招紫色、終結技橘色，和 S31 一樣；普通的沒有顏色 */
fun hitColor(hit: Hit): Color? = when (hit) {
    Hit.PLAIN -> null
    Hit.BIG -> Color(0xFFC9A2FF)
    Hit.FINISH -> Color(0xFFFF9A3D)
}

/** 圖示的形狀也不同，不只靠顏色 */
@Composable
private fun HitIcon(hit: Hit, color: Color, size: Dp) {
    Icon(if (hit == Hit.BIG) Icons.Filled.Star else Icons.Outlined.Bolt, contentDescription = hit.word, Modifier.size(size), tint = color)
}

/** 標題旁邊的「大招」「終結技」 */
@Composable
fun HitWord(hit: Hit) {
    val color = hitColor(hit) ?: return
    Text(hit.word, style = MaterialTheme.typography.labelMedium, color = color, modifier = Modifier.padding(start = 10.dp))
}

/** 技能名稱；[tint] 是名稱本身的顏色，沒指定就跟著種類 */
@Composable
fun SkillName(name: String, hit: Hit, style: TextStyle, modifier: Modifier = Modifier, tint: Color? = null) {
    val color = hitColor(hit)
    Row(modifier, verticalAlignment = Alignment.CenterVertically) {
        val icon = with(LocalDensity.current) { (style.fontSize * 0.95f).toDp() }
        if (color != null && tint == null) {
            HitIcon(hit, color, icon)
            Spacer(Modifier.width(6.dp))
        }
        Text(name, style = style, color = tint ?: color ?: MaterialTheme.colorScheme.onSurface, maxLines = 2, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f, fill = false))
        if (color != null && tint != null) {
            Spacer(Modifier.width(6.dp))
            HitIcon(hit, color, icon)
        }
    }
}

/** 之前按過的技能，新的在前；放不下就換行，最多兩行 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun SkillChips(names: List<PanelPast>, modifier: Modifier = Modifier) {
    FlowRow(
        modifier,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
        maxLines = 2,
    ) {
        names.forEachIndexed { i, (n, hit, quality) ->
            Surface(color = MaterialTheme.colorScheme.surfaceContainerHighest, shape = RoundedCornerShape(8.dp)) {
                Row(Modifier.padding(horizontal = 10.dp, vertical = 5.dp), verticalAlignment = Alignment.CenterVertically) {
                    val color = hitColor(hit)
                    if (color != null) {
                        HitIcon(hit, color, 16.dp)
                        Spacer(Modifier.width(4.dp))
                    }
                    Text(
                        n,
                        style = MaterialTheme.typography.labelLarge,
                        color = quality?.ink ?: color ?: if (i < 2) MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
        }
    }
}

private val OnDeep = Color(0xFF1C4F35)
private val OnSoft = Color(0xFF172B22)
private val OffText = Color(0xFF7C8696)

@Composable
private fun PanelTile(c: PanelCell, full: Boolean, enabled: Boolean, onTap: (Int) -> Unit) {
    val colors = MaterialTheme.colorScheme
    val (bg, fg, sub) = tileColors(c)
    val shape = RoundedCornerShape(14.dp)
    if (c.kind == "step") {
        StepTile(c, enabled, bg, shape, onTap)
        return
    }
    val body: @Composable () -> Unit = { TileBody(c, full, fg, sub) }
    if (c.kind == "still") {
        Surface(color = bg, shape = shape, border = BorderStroke(1.dp, colors.outlineVariant), content = body)
        return
    }
    val toggle = Modifier.semantics {
        c.on?.let {
            role = Role.Switch
            toggleableState = if (it) ToggleableState.On else ToggleableState.Off
        }
    }
    Surface(onClick = { onTap(0) }, enabled = enabled, color = bg, shape = shape, modifier = toggle, content = body)
}

/** 底色、名稱、說明 */
@Composable
internal fun tileColors(c: PanelCell): Triple<Color, Color, Color> {
    val colors = MaterialTheme.colorScheme
    return when {
        c.kind == "still" -> Triple(Color.Transparent, colors.onSurface, colors.onSurfaceVariant)
        c.look == PanelCell.Look.OFF -> Triple(colors.surfaceContainerLow, OffText, OffText)
        c.look == PanelCell.Look.ASK -> Triple(Flag.Yellow, Flag.on(Flag.Yellow), Flag.on(Flag.Yellow))
        c.on == true -> Triple(OnSoft, colors.onSurface, Flag.Green)
        c.look == PanelCell.Look.ON -> Triple(OnDeep, Color.White, Color(0xFFB5EBCB))
        else -> Triple(colors.surfaceContainerHigh, colors.onSurface, colors.onSurfaceVariant)
    }
}

/** 圖示的顏色 */
@Composable
internal fun tileMark(c: PanelCell, fg: Color): Color = when {
    c.look == PanelCell.Look.ON -> Flag.Green
    c.look != PanelCell.Look.PLAIN -> fg
    c.tone == PanelCell.Tone.GOOD -> Flag.Green
    c.tone == PanelCell.Tone.WARN -> Flag.Yellow
    else -> MaterialTheme.colorScheme.primary
}

@Composable
private fun TileBody(c: PanelCell, full: Boolean, fg: Color, sub: Color) {
    // 選按鍵的頁面：像鍵帽，字放中間
    if (c.cols > 3) {
        Column(
            Modifier.fillMaxWidth().heightIn(min = 60.dp).padding(6.dp),
            verticalArrangement = Arrangement.Center,
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Text(c.label, style = MaterialTheme.typography.titleMedium, color = fg, maxLines = 1)
            if (c.value.isNotBlank()) Text(c.value, style = MaterialTheme.typography.labelSmall, color = sub, maxLines = 1)
        }
        return
    }
    // 半寬的一律留兩行說明的高度，同一列才會一樣高
    Column(
        Modifier.fillMaxWidth().heightIn(min = if (full) 72.dp else 98.dp).padding(14.dp),
        verticalArrangement = if (full || (c.value.isBlank() && c.on == null)) Arrangement.Center else Arrangement.Top,
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            panelIcon(c.icon).takeIf { c.on == null }?.let {
                Icon(it, contentDescription = null, Modifier.size(22.dp), tint = tileMark(c, fg))
                Spacer(Modifier.width(8.dp))
            }
            Text(c.label, style = MaterialTheme.typography.titleMedium, color = fg, maxLines = 2, overflow = TextOverflow.Ellipsis)
        }
        if (c.value.isNotBlank() || c.on != null) {
            Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.padding(top = 4.dp)) {
                Text(
                    c.value,
                    style = MaterialTheme.typography.bodyMedium,
                    color = sub,
                    maxLines = 3,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f),
                )
                if (c.on != null) {
                    Switch(
                        checked = c.on,
                        onCheckedChange = null,
                        colors = SwitchDefaults.colors(checkedTrackColor = Flag.Green, checkedThumbColor = OnSoft),
                    )
                } else if (c.kind == "open" || c.kind == "quest" || c.kind == "guide") {
                    Icon(Icons.Outlined.ChevronRight, contentDescription = null, Modifier.size(20.dp), tint = sub)
                }
            }
        }
        c.bar?.let { Meter(it, Flag.Blue, Modifier.padding(top = 8.dp), height = 5.dp) }
    }
}

@Composable
private fun StepTile(c: PanelCell, enabled: Boolean, bg: Color, shape: RoundedCornerShape, onTap: (Int) -> Unit) {
    Surface(color = bg, shape = shape) {
        Column(Modifier.fillMaxWidth().heightIn(min = 98.dp).padding(10.dp), horizontalAlignment = Alignment.CenterHorizontally) {
            Text(
                c.label,
                style = MaterialTheme.typography.labelLarge,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                textAlign = TextAlign.Center,
                maxLines = 2,
            )
            Row(verticalAlignment = Alignment.CenterVertically) {
                FilledTonalIconButton(onClick = { onTap(-1) }, enabled = enabled, modifier = Modifier.size(48.dp)) {
                    Icon(Icons.Outlined.Remove, contentDescription = "${c.label} 減少")
                }
                Box(Modifier.weight(1f), contentAlignment = Alignment.Center) {
                    Text(
                        c.value,
                        style = MaterialTheme.typography.titleMedium,
                        maxLines = 1,
                        modifier = Modifier.semantics { contentDescription = "${c.label} ${c.value}" },
                    )
                }
                FilledTonalIconButton(onClick = { onTap(1) }, enabled = enabled, modifier = Modifier.size(48.dp)) {
                    Icon(Icons.Outlined.Add, contentDescription = "${c.label} 增加")
                }
            }
        }
    }
}

/** 主控台用 Windows 的圖示字碼，手機換成 Material 的同義圖示 */
internal fun panelIcon(code: Int): ImageVector? = when (code) {
    0xE734 -> Icons.Outlined.StarBorder
    0xE7BA -> Icons.Outlined.WarningAmber
    0xE90F -> Icons.Outlined.Build
    0xE7B8 -> Icons.Outlined.Inventory2
    0xE930 -> Icons.Outlined.CheckCircle
    0xE7C1 -> Icons.Outlined.OutlinedFlag
    0xEA8F -> Icons.Outlined.Notifications
    0xE74A -> Icons.Outlined.ArrowUpward
    0xE768 -> Icons.Outlined.PlayArrow
    0xE71A -> Icons.Outlined.Stop
    0xE769 -> Icons.Outlined.Pause
    0xE945 -> Icons.Outlined.Bolt
    0xE9F9 -> Icons.Outlined.Assessment
    0xE80F -> Icons.Outlined.Home
    0xF272 -> Icons.Outlined.TrackChanges
    0xE95E -> Icons.Outlined.MonitorHeart
    0xE8A9 -> Icons.Outlined.GridView
    0xE825 -> Icons.Outlined.AccountBalance
    0xE77B -> Icons.Outlined.Person
    0xE8CB -> Icons.Outlined.SwapVert
    0xE902 -> Icons.Outlined.Groups
    0xEA18 -> Icons.Outlined.Shield
    0xE7F4 -> Icons.Outlined.DesktopWindows
    0xE716 -> Icons.Outlined.People
    0xE708 -> Icons.Outlined.DarkMode
    0xE70F -> Icons.Outlined.Edit
    0xE765 -> Icons.Outlined.Keyboard
    0xE713 -> Icons.Outlined.Settings
    0xE73E -> Icons.Outlined.Check
    0xE703 -> Icons.Outlined.Cable
    0xE7F5 -> Icons.Outlined.Speaker
    0xE736 -> Icons.AutoMirrored.Outlined.MenuBook
    0xE72C -> Icons.Outlined.Refresh
    0xE7A7 -> Icons.AutoMirrored.Outlined.Undo
    0xE74E -> Icons.Outlined.Save
    0xE8C8 -> Icons.Outlined.ContentCopy
    0xE7FC -> Icons.Outlined.SportsEsports
    0xE711 -> Icons.Outlined.Close
    0xE8FD -> Icons.AutoMirrored.Outlined.List
    0xE72B -> Icons.AutoMirrored.Outlined.ArrowBack
    else -> null
}
