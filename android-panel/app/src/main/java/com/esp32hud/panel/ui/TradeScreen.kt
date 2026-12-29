package com.esp32hud.panel.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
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
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExposedDropdownMenuBox
import androidx.compose.material3.ExposedDropdownMenuDefaults
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.MenuAnchorType
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.esp32hud.panel.Goods
import com.esp32hud.panel.PanelRepository
import com.esp32hud.panel.Tip
import com.esp32hud.panel.TradeBook
import com.esp32hud.panel.TradeLine
import com.esp32hud.panel.TradeNeed
import com.esp32hud.panel.TradeRoutes
import com.esp32hud.panel.TradeSkill
import com.esp32hud.panel.TradeStep
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

/** 不是專業編號的兩頁 */
private const val START = -1
private const val BAGS = -2

/**
 * 練專業：幾級做什麼、要多少材料。資料存在手機裡，電腦沒開也能查；
 * 和 S31 上的「練專業」是同一份路線。從別頁進來時給 [onLeave]，最外層才有返回
 */
@Composable
fun TradeTab(now: Long, onLeave: (() -> Unit)? = null) {
    val saved by TradeBook.saved.collectAsStateWithLifecycle()
    val state by PanelRepository.state.collectAsStateWithLifecycle()
    var page by rememberSaveable { mutableIntStateOf(0) }
    var line by rememberSaveable { mutableIntStateOf(0) }
    // 空的＝跟著遊戲裡現在的角色
    var picked by rememberSaveable { mutableStateOf("") }
    val list = rememberLazyListState()

    val goods = saved.goods
    val who = picked.ifEmpty { goods?.who.orEmpty() }.let { w -> if (goods?.people?.any { it.name == w } == true) w else goods?.people?.firstOrNull()?.name.orEmpty() }
    val prof = goods?.people?.firstOrNull { it.name == who }?.prof.orEmpty()
    val skill = saved.routes?.skills?.firstOrNull { it.id == page }
    val at = skill?.lines?.firstOrNull { it.id == line }

    BackHandler(enabled = page != 0) { if (at != null) line = 0 else page = 0 }
    Box(Modifier.fillMaxSize(), contentAlignment = Alignment.TopCenter) {
        when {
            page == START -> Page("新手先看", { page = 0 }) { tips(TradeBook.intro.start) }
            page == BAGS && goods != null -> BagPage(goods) { page = 0 }
            skill != null && at != null -> key(who, at.id) {
                LinePage(saved.routes!!, skill, at, prof[at.id], who, goods) { line = 0 }
            }
            page > 0 -> SkillPage(page, skill, prof, onLine = { line = it }) { page = 0 }
            else -> LazyColumn(wide(), state = list) {
                item(key = "head") {
                    if (onLeave != null) Top("練專業", onLeave)
                    val note = when {
                        !saved.loaded -> "正在讀取手機裡的資料…"
                        saved.routes == null && state.linkAlive(now) -> "正在從主控台拿升級路線…一直沒有的話，請確認主控台已更新到最新版。"
                        saved.routes == null -> "手機裡還沒有升級路線。和電腦的主控台連上一次，就會自動存進來，之後不用開電腦。下面的介紹現在就能看。"
                        else -> "已經存在手機裡，電腦沒開也能查。資料更新：${SimpleDateFormat("M/d HH:mm", Locale.TAIWAN).format(Date(saved.atMs))}"
                    }
                    if (saved.routes == null) EmptyNote(note, Modifier.padding(top = 16.dp))
                    else Quiet(note, Modifier.padding(top = 16.dp))
                    if (goods != null && goods.people.isNotEmpty()) WhoPicker(goods, who) { picked = it }
                }
                item(key = "start") { Entry("新手先看", "怎麼選、去哪裡學") { page = START } }
                if (goods != null) item(key = "bags") { Entry("所有人物材料", "背包、銀行、戰隊銀行加在一起") { page = BAGS } }
                val all = saved.routes?.skills?.map { it.id to it.name } ?: TradeBook.intro.skills.map { it.first to it.second }
                val known = all.filter { (id, _) -> saved.routes?.skills?.firstOrNull { it.id == id }?.let { s -> s.id in prof || s.lines.any { it.id in prof } } == true }
                if (known.isNotEmpty()) {
                    item(key = "mine") { SectionTitle("${who}學會的") }
                    items(known, key = { it.first }) { (id, name) ->
                        Entry(name, best(saved.routes!!.skills.first { it.id == id }, prof)) { page = id }
                    }
                }
                item(key = "more") { SectionTitle(if (known.isEmpty()) "全部的專業" else "其他專業") }
                items(all - known.toSet(), key = { it.first }) { (id, name) ->
                    Entry(name, TradeBook.intro.about(id).firstOrNull()?.second.orEmpty()) { page = id }
                }
                item(key = "end") { Spacer(Modifier.height(24.dp)) }
            }
        }
    }
}

/** 練到一半的那個資料片 */
private fun best(s: TradeSkill, prof: Map<Int, Int>): String {
    val l = s.lines.firstOrNull { (prof[it.id] ?: return@firstOrNull false) < it.max } ?: s.lines.lastOrNull { it.id in prof } ?: return "學會了"
    return "${s.place(l)}　${prof[l.id]} / ${l.max} 級"
}

/** 橫向時限制寬度，一行才不會太長 */
internal fun wide() = Modifier.widthIn(max = 720.dp).fillMaxSize().padding(horizontal = 16.dp)

@Composable
internal fun Quiet(text: String, modifier: Modifier = Modifier) {
    Text(text, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = modifier)
}

@Composable
private fun Page(title: String, onBack: () -> Unit, content: LazyListScope.() -> Unit) {
    LazyColumn(wide()) {
        item(key = "top") { Top(title, onBack) }
        content()
        item(key = "end") { Spacer(Modifier.height(24.dp)) }
    }
}

@Composable
internal fun Top(title: String, onBack: () -> Unit) {
    // 往左移掉按鈕本身的內距，字才會和內文對齊
    TextButton(onClick = onBack, modifier = Modifier.padding(top = 4.dp).offset(x = (-12).dp).heightIn(min = 48.dp)) { Text("返回") }
    Text(title, style = MaterialTheme.typography.headlineSmall, modifier = Modifier.semantics { heading() })
}

@Composable
internal fun Entry(title: String, note: String, color: Color = MaterialTheme.colorScheme.onSurfaceVariant, onClick: () -> Unit) {
    Column(
        Modifier
            .fillMaxWidth()
            .clickable(role = Role.Button, onClick = onClick)
            .heightIn(min = 64.dp)
            .padding(vertical = 10.dp),
        verticalArrangement = Arrangement.Center,
    ) {
        Text(title, style = MaterialTheme.typography.titleMedium)
        if (note.isNotEmpty()) Text(note, style = MaterialTheme.typography.bodyMedium, color = color, modifier = Modifier.padding(top = 2.dp))
    }
    HorizontalDivider(color = MaterialTheme.colorScheme.surfaceContainerHigh)
}

internal fun LazyListScope.tips(l: List<Tip>) = items(l) { (a, b) ->
    Text(a, style = MaterialTheme.typography.titleMedium, modifier = Modifier.padding(top = 16.dp))
    Text(b, style = MaterialTheme.typography.bodyLarge, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(top = 2.dp))
}

@Composable
private fun WhoPicker(goods: Goods, who: String, onPick: (String) -> Unit) = Picker(
    "看哪個角色的等級和材料",
    who,
    goods.people.sortedByDescending { it.level }.map { p -> p.name to if (p.level > 0) "${p.name}　${p.level} 級" else p.name },
    Modifier.padding(vertical = 12.dp),
    onPick,
)

/** 下拉選單；[options] 是（選了什麼, 顯示的字） */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun <T> Picker(label: String, value: String, options: List<Pair<T, String>>, modifier: Modifier = Modifier, onPick: (T) -> Unit) {
    var open by remember { mutableStateOf(false) }
    ExposedDropdownMenuBox(expanded = open, onExpandedChange = { open = it }, modifier = modifier) {
        OutlinedTextField(
            value = value,
            onValueChange = {},
            readOnly = true,
            singleLine = true,
            label = { Text(label) },
            trailingIcon = { ExposedDropdownMenuDefaults.TrailingIcon(open) },
            modifier = Modifier.fillMaxWidth().menuAnchor(MenuAnchorType.PrimaryNotEditable),
        )
        ExposedDropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            options.forEach { (v, name) ->
                DropdownMenuItem(
                    text = { Text(name, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                    onClick = {
                        open = false
                        onPick(v)
                    },
                )
            }
        }
    }
}

/** 一個專業：做什麼用，和每個資料片練到哪 */
@Composable
private fun SkillPage(id: Int, skill: TradeSkill?, prof: Map<Int, Int>, onLine: (Int) -> Unit, onBack: () -> Unit) {
    val name = skill?.name ?: TradeBook.intro.skills.firstOrNull { it.first == id }?.second.orEmpty()
    Page(name, onBack) {
        tips(TradeBook.intro.about(id))
        item(key = "lines") { SectionTitle("選資料片") }
        if (skill == null) {
            item(key = "none") { EmptyNote("手機裡還沒有升級路線。和電腦的主控台連上一次，就會自動存進來。") }
            return@Page
        }
        item(key = "tip") { Quiet("每個資料片分開練。", Modifier.padding(bottom = 4.dp)) }
        // 學過的在前，再來是新的資料片
        items(skill.lines.asReversed().sortedBy { it.id !in prof }, key = { it.id }) { l ->
            val r = prof[l.id]
            val done = r != null && r >= l.max
            Entry(skill.place(l), if (r == null) "還沒學" else if (done) "練滿了，$r 級" else "$r / ${l.max} 級", if (done) Flag.Green else MaterialTheme.colorScheme.onSurfaceVariant) { onLine(l.id) }
        }
    }
}

/** 一個資料片：幾級做什麼、要準備的材料 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun LinePage(routes: TradeRoutes, skill: TradeSkill, line: TradeLine, rank: Int?, who: String, goods: Goods?, onBack: () -> Unit) {
    val title = "${skill.name}・${skill.place(line)}"
    if (skill.gathers) {
        Page(title, onBack) {
            item(key = "rank") { Quiet(if (rank == null) "還沒學，或還沒登入過這個角色" else "$who 現在 $rank / ${line.max} 級", Modifier.padding(top = 4.dp)) }
            tips(TradeBook.intro.how(skill.id, skill.place(line)))
        }
        return
    }
    val known = maxOf(rank ?: 1, 1)
    // 沒連線時等級可能是舊的，可以自己改
    var from by rememberSaveable(known) { mutableIntStateOf(known) }
    var tab by rememberSaveable { mutableIntStateOf(0) }
    val stock = remember(goods, who) { goods?.stock(who).orEmpty() }
    val start = from.coerceIn(1, line.max)
    val plan = remember(line, start, stock) { routes.plan(line, start, stock) }
    val current = plan.crafts.indexOfFirst { it > 0 }
    val end = line.steps.lastOrNull()?.to ?: 0

    Page(title, onBack) {
        item(key = "from") {
            Row(Modifier.padding(top = 12.dp), verticalAlignment = Alignment.CenterVertically) {
                NumberField("從幾級算", from, Modifier.width(120.dp)) { from = it }
                Quiet(
                    if (rank == null) "還沒學，或還沒登入過這個角色。可以自己改等級。" else "$who 記到的是 $rank / ${line.max} 級，不對可以自己改。",
                    Modifier.padding(start = 12.dp).weight(1f),
                )
            }
            SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth().padding(top = 12.dp)) {
                listOf("做什麼", "要準備的材料").forEachIndexed { i, t ->
                    SegmentedButton(tab == i, { tab = i }, SegmentedButtonDefaults.itemShape(i, 2), modifier = Modifier.heightIn(min = 48.dp)) { Text(t) }
                }
            }
            Quiet(
                when {
                    current < 0 && start >= line.max -> "已經練到頂了。"
                    current < 0 -> "$start 級以後沒有省材料的做法，要做難一點的配方。"
                    tab == 1 -> "從 $start 級練到 $end 級。「還差」已扣掉這個角色和戰隊銀行有的；升級要靠運氣，多準備一點比較保險。"
                    end < line.max -> "路線只到 $end 級，後面要做難一點的配方。升級要靠運氣，數字都是大約。"
                    else -> "升級要靠運氣，數字都是大約。"
                },
                Modifier.padding(top = 12.dp, bottom = 4.dp),
            )
        }
        if (tab == 0) {
            // 現在要做的放最上面，練過的收到後面
            val (past, todo) = line.steps.indices.partition { plan.crafts[it] == 0 }
            items(todo) { StepRow(routes, line.steps[it], plan.crafts[it], it == current) }
            if (past.isNotEmpty()) item(key = "past") { SectionTitle("已經練過的") }
            items(past) { StepRow(routes, line.steps[it], 0, false) }
        } else items(plan.needs, key = { it.name }) { NeedRow(it) }
    }
}

@Composable
private fun StepRow(routes: TradeRoutes, s: TradeStep, crafts: Int, now: Boolean) {
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant
    val type = MaterialTheme.typography
    Column(Modifier.fillMaxWidth().padding(vertical = 12.dp)) {
        if (now) Text("現在做這個", style = type.labelLarge, color = Flag.Green)
        Text(s.name, style = type.titleMedium, color = if (crafts == 0) quiet else MaterialTheme.colorScheme.onSurface)
        Text(
            if (crafts == 0) "${s.from} 到 ${s.to} 級" else "${s.from} 到 ${s.to} 級，大約做 $crafts 個",
            style = type.bodyMedium,
            color = if (now) Flag.Green else quiet,
            modifier = Modifier.padding(top = 2.dp),
        )
        if (crafts > 0) {
            Text(
                s.mats.joinToString("、") { (id, k) -> "${routes.item(id)} ${k * crafts}" },
                style = type.bodyLarge,
                modifier = Modifier.padding(top = 6.dp),
            )
            val note = when {
                s.paper != null -> "要先買到「${s.paper}」學會"
                s.learn > s.from -> "訓練師大約 ${s.learn} 級才教，還沒到就繼續做上一樣"
                else -> null
            }
            if (note != null) Text(note, style = type.bodyMedium, color = Flag.Yellow, modifier = Modifier.padding(top = 4.dp))
        }
    }
    HorizontalDivider(color = MaterialTheme.colorScheme.surfaceContainerHigh)
}

@Composable
private fun NeedRow(n: TradeNeed) {
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant
    Row(Modifier.fillMaxWidth().heightIn(min = 56.dp).padding(vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f).padding(end = 12.dp)) {
            Text(n.name, style = MaterialTheme.typography.titleMedium)
            val say = listOfNotNull(
                "一共要 ${n.need}",
                if (n.make > 0) "自己先做 ${n.make} 個" + (if (n.slow) "，一天只能做一次" else "") else null,
                if (n.others > 0) "別的角色有 ${n.others}" else null,
            )
            Text(say.joinToString("；"), style = MaterialTheme.typography.bodyMedium, color = quiet, modifier = Modifier.padding(top = 2.dp))
        }
        val (t, c) = when {
            n.short > 0 -> "還差 ${n.short}" to Flag.Yellow
            n.make > 0 -> "自己做" to Flag.Blue
            else -> "夠了" to Flag.Green
        }
        Text(t, style = MaterialTheme.typography.titleMedium, color = c)
    }
    HorizontalDivider(color = MaterialTheme.colorScheme.surfaceContainerHigh)
}

/** 全部角色的材料，可以打字找 */
@Composable
private fun BagPage(goods: Goods, onBack: () -> Unit) {
    var text by rememberSaveable { mutableStateOf("") }
    val rows = remember(goods, text) { goods.rows.filter { text.isBlank() || text.trim() in it.name } }
    Page("所有人物材料", onBack) {
        item(key = "find") {
            OutlinedTextField(
                value = text,
                onValueChange = { text = it.take(30) },
                singleLine = true,
                label = { Text("找材料") },
                trailingIcon = if (text.isEmpty()) null else ({ TextButton(onClick = { text = "" }, modifier = Modifier.heightIn(min = 48.dp)) { Text("清除") } }),
                modifier = Modifier.fillMaxWidth().padding(vertical = 12.dp),
            )
            if (rows.isEmpty()) EmptyNote(if (goods.rows.isEmpty()) "還沒有記到材料。登入遊戲、打開銀行一次，再和主控台連上就會有。" else "沒有這種材料。")
        }
        items(rows, key = { it.name }) { r ->
            Row(Modifier.fillMaxWidth().heightIn(min = 56.dp).padding(vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f).padding(end = 12.dp)) {
                    Text(r.name, style = MaterialTheme.typography.titleMedium)
                    Quiet(r.where.joinToString("、") { "${it.first} ${it.second}" }, Modifier.padding(top = 2.dp))
                }
                Text("${r.total}", style = MaterialTheme.typography.titleMedium)
            }
            HorizontalDivider(color = MaterialTheme.colorScheme.surfaceContainerHigh)
        }
    }
}
