package com.esp32hud.panel.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.esp32hud.panel.PanelRepository
import com.esp32hud.panel.QuestBook
import com.esp32hud.panel.QuestRoutes
import com.esp32hud.panel.RouteItem
import com.esp32hud.panel.RouteMe
import com.esp32hud.panel.RoutePart
import com.esp32hud.panel.RoutePick
import com.esp32hud.panel.Take
import com.esp32hud.panel.TradeBook

/** 職業的編號和名稱，順序和主控台一樣 */
internal val CLASSES = listOf(
    "warrior" to "戰士", "paladin" to "聖騎士", "hunter" to "獵人", "rogue" to "盜賊", "priest" to "牧師",
    "death_knight" to "死亡騎士", "shaman" to "薩滿", "mage" to "法師", "warlock" to "術士", "monk" to "武僧",
    "druid" to "德魯伊", "demon_hunter" to "惡魔獵人", "evoker" to "喚能師",
)

internal fun className(id: String): String = CLASSES.firstOrNull { it.first == id }?.second ?: "還沒選"

@Composable
internal fun Take.color(): Color = when (this) {
    Take.Must -> Flag.Green
    Take.Along -> Flag.Blue
    Take.Skip -> MaterialTheme.colorScheme.onSurfaceVariant
}

/** 升級路線：照種族、職業排好去哪裡，哪些任務一定要接、哪些不用接 */
@Composable
fun RouteTab(now: Long, onBack: () -> Unit) {
    val state by PanelRepository.state.collectAsStateWithLifecycle()
    val alive = state.linkAlive(now)
    val prefs by PanelRepository.prefs.collectAsStateWithLifecycle()
    val goods by TradeBook.saved.collectAsStateWithLifecycle()
    val saved by QuestBook.routes.collectAsStateWithLifecycle()
    val list = rememberLazyListState()
    var part by rememberSaveable { mutableStateOf("") }
    var reading by rememberSaveable { mutableStateOf(longArrayOf()) }

    val game = goods.goods?.me?.takeIf { it.cls.isNotEmpty() }
    val pick = remember(prefs.routePick) { RoutePick.parse(prefs.routePick) }
    val me = remember(pick, game) { pick.on(game) }
    val change = { p: RoutePick -> PanelRepository.updatePrefs { it.copy(routePick = p.text()) } }
    val routes = saved
    if (routes == null) {
        BackHandler(onBack = onBack)
        Box(Modifier.fillMaxSize(), contentAlignment = Alignment.TopCenter) {
            LazyColumn(wide()) {
                item {
                    Top("升級路線", onBack)
                    SaveCard(alive, "升級路線跟任務攻略一起存在手機裡。")
                }
            }
        }
        return
    }
    val path = remember(routes, me) { routes.path(me) }
    // 不是遊戲裡那個角色就不知道做到哪
    val at = remember(routes, me, path) { if (me.level > 0) routes.now(me) else -1 }

    // 讀完回來要停在原本的地方，所以捲動位置放在這裡
    val partList = key(part) { rememberLazyListState() }
    val current = reading.lastOrNull()
    if (current != null) {
        QuestReader(
            id = current,
            alive = alive,
            showing = current == state.quests?.now,
            canShow = alive,
            onOpen = { reading = reading + it },
            onBack = { reading = reading.copyOf(reading.size - 1) },
        )
        return
    }
    val open = path.firstOrNull { it.key == part }
    if (open != null) {
        BackHandler { part = "" }
        Box(Modifier.fillMaxSize(), contentAlignment = Alignment.TopCenter) {
            PartPage(routes, open, me, partList, onRead = { reading = longArrayOf(it) }) { part = "" }
        }
        return
    }

    BackHandler(onBack = onBack)
    Box(Modifier.fillMaxSize(), contentAlignment = Alignment.TopCenter) {
        LazyColumn(wide(), state = list) {
            item(key = "top") {
                Top("升級路線", onBack)
                path.getOrNull(at)?.let { p ->
                    val l = remember(routes, me, p) { routes.items(p.key, me) }
                    val next = l.getOrNull(routes.next(l))
                    Entry("現在：${routes.guide(p.key)?.name.orEmpty()}", if (next != null) "接下來做「${next.name}」" else "這一段要接的都做完了", Flag.Green) { part = p.key }
                }
                Quiet("要不要接是從任務的前後關係推出來的，不是官方說法。", Modifier.padding(top = 12.dp))
                Choices(routes, me, pick, change)
                if (pick != RoutePick()) {
                    Quiet("這裡選的只影響手機；S31 和電腦照原本的。", Modifier.padding(top = 12.dp))
                    if (game != null) {
                        TextButton(onClick = { change(RoutePick()) }, modifier = Modifier.offset(x = (-12).dp).heightIn(min = 48.dp)) { Text("改回遊戲裡的角色") }
                    }
                }
                if (me.race.isEmpty()) Quiet("還沒選種族，先照聯盟排。", Modifier.padding(top = 12.dp))
            }
            itemsIndexed(path, key = { i, p -> "$i ${p.key}" }) { i, p ->
                if (i == 0 || path[i - 1].group != p.group) SectionTitle(QuestRoutes.LEVELS[p.group])
                val g = routes.guide(p.key)
                val l = remember(routes, me, p) { routes.items(p.key, me) }
                Entry(
                    g?.name.orEmpty(),
                    (if (i == at) "現在到這裡　" else "") + count(l),
                    if (i == at) Flag.Green else MaterialTheme.colorScheme.onSurfaceVariant,
                ) { part = p.key }
            }
            item(key = "end") { Spacer(Modifier.height(24.dp)) }
        }
    }
}

/** 「一定要接 12 個，做完 3 個」 */
private fun count(l: List<RouteItem>): String {
    val must = l.count { it.take == Take.Must }
    val along = l.count { it.take == Take.Along }
    val done = l.count { it.state == 2 }
    return listOfNotNull(
        if (must > 0) "一定要接 $must 個" else null,
        if (along > 0) "順路 $along 個" else null,
        if (done > 0) "做完 $done 個" else null,
    ).joinToString("，").ifEmpty { "沒有要接的任務" }
}

@Composable
private fun Choices(routes: QuestRoutes, me: RouteMe, pick: RoutePick, change: (RoutePick) -> Unit) {
    Column(Modifier.padding(top = 12.dp)) {
        Picker("職業", className(me.cls), CLASSES) { change(pick.copy(cls = it)) }
        val sides = listOf("A" to "聯盟", "H" to "部落")
        val races = remember(routes) { sides.flatMap { (s, n) -> routes.races.filter { it.side == s || it.side == "N" }.map { (it.id to s) to "${it.name}（$n）" } } }
        Picker(
            "種族",
            races.firstOrNull { it.first == me.race to me.side }?.second ?: "還沒選",
            races,
            Modifier.padding(top = 12.dp),
        ) { (r, s) -> change(pick.copy(race = r, side = s)) }
        val era = routes.era(me.era)
        Picker("10 到 70 級去哪", era?.name.orEmpty(), routes.eras.map { it.id to it.name }, Modifier.padding(top = 12.dp)) { change(pick.copy(era = it)) }
        if (!era?.tip.isNullOrEmpty()) Quiet(era!!.tip, Modifier.padding(top = 4.dp))
        if (routes.canChooseHome(me)) {
            Row(
                Modifier
                    .fillMaxWidth()
                    .toggleable(me.home, role = Role.Switch) { change(pick.copy(home = if (it) "1" else "0")) }
                    .heightIn(min = 56.dp)
                    .padding(top = 8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Column(Modifier.weight(1f).padding(end = 12.dp)) {
                    Text("從種族自己的家鄉開始", style = MaterialTheme.typography.bodyLarge)
                    Quiet("關著就是走放逐之境")
                }
                Switch(checked = me.home, onCheckedChange = null)
            }
        }
    }
}

/** 一段：照順序要接哪些任務 */
@Composable
private fun PartPage(
    routes: QuestRoutes,
    part: RoutePart,
    me: RouteMe,
    list: LazyListState,
    onRead: (Long) -> Unit,
    onBack: () -> Unit,
) {
    val guide = routes.guide(part.key)
    val all = remember(routes, me, part) { routes.items(part.key, me) }
    val next = remember(all) { all.getOrNull(routes.next(all))?.id }
    var every by rememberSaveable { mutableStateOf(false) }
    val rows = remember(all, every) { if (every) all else all.filter { it.take != Take.Skip } }
    LazyColumn(wide(), state = list) {
        item(key = "top") {
            Top(guide?.name.orEmpty(), onBack)
            Quiet(QuestRoutes.LEVELS[part.group] + "　" + count(all), Modifier.padding(top = 4.dp))
            if (!guide?.tip.isNullOrEmpty()) Text(guide!!.tip, style = MaterialTheme.typography.bodyLarge, modifier = Modifier.padding(top = 8.dp))
            SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth().padding(vertical = 12.dp)) {
                listOf("只看要接的", "全部列出來").forEachIndexed { i, t ->
                    SegmentedButton(every == (i == 1), { every = i == 1 }, SegmentedButtonDefaults.itemShape(i, 2), modifier = Modifier.heightIn(min = 48.dp)) { Text(t) }
                }
            }
            if (rows.isEmpty()) EmptyNote("這一段沒有要接的任務。")
        }
        itemsIndexed(rows, key = { i, r -> "$i ${r.id}" }) { _, r -> ItemRow(r, r.id == next) { onRead(r.id) } }
        item(key = "end") { Spacer(Modifier.height(24.dp)) }
    }
}

@Composable
private fun ItemRow(r: RouteItem, next: Boolean, onClick: () -> Unit) {
    val type = MaterialTheme.typography
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant
    Column(
        Modifier
            .fillMaxWidth()
            .clickable(role = Role.Button, onClickLabel = "看這個任務的攻略", onClick = onClick)
            .heightIn(min = 64.dp)
            .padding(vertical = 10.dp),
    ) {
        if (next) Text("接下來做這個", style = type.labelLarge, color = Flag.Green)
        Text(r.name, style = type.titleMedium, color = if (r.state == 2 || r.take == Take.Skip) quiet else MaterialTheme.colorScheme.onSurface)
        Row(Modifier.padding(top = 2.dp)) {
            val (t, c) = when (r.state) {
                2 -> "做完了" to quiet
                1 -> "在身上" to Flag.Yellow
                else -> r.take.text to r.take.color()
            }
            Text(t, style = type.bodyMedium, color = c, modifier = Modifier.padding(end = 12.dp))
            Text(r.why, style = type.bodyMedium, color = quiet, modifier = Modifier.weight(1f))
        }
    }
    HorizontalDivider(color = MaterialTheme.colorScheme.surfaceContainerHigh)
}
