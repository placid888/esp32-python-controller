package com.esp32hud.panel.ui

import androidx.activity.compose.BackHandler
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
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.esp32hud.panel.LessonMove
import com.esp32hud.panel.PanelRepository
import com.esp32hud.panel.QuestBook
import com.esp32hud.panel.TradeBook

/** 技能怎麼按：幾級學到什麼、先按哪一個、為什麼 */
@Composable
fun LessonTab(now: Long, onBack: () -> Unit) {
    val state by PanelRepository.state.collectAsStateWithLifecycle()
    val goods by TradeBook.saved.collectAsStateWithLifecycle()
    val saved by QuestBook.lessons.collectAsStateWithLifecycle()
    // 空的＝跟著遊戲裡的角色
    var cls by rememberSaveable { mutableStateOf("") }
    var spec by rememberSaveable { mutableStateOf("") }
    var tab by rememberSaveable { mutableIntStateOf(0) }
    var stage by rememberSaveable { mutableIntStateOf(-1) }
    BackHandler(onBack = onBack)

    val book = saved?.takeIf { it.all.isNotEmpty() }
    val me = goods.goods?.me?.takeIf { m -> book?.all?.any { it.cls == m.cls } == true }
    val mine = cls.ifEmpty { me?.cls ?: book?.all?.first()?.cls.orEmpty() }
    val specs = book?.all?.filter { it.cls == mine }.orEmpty()
    val lesson = specs.firstOrNull { it.spec == spec } ?: specs.firstOrNull { mine == me?.cls && it.spec == me.spec } ?: specs.firstOrNull()
    val level = me?.level?.takeIf { mine == me.cls && it > 0 }
    // 換專精就回到現在的等級
    LaunchedEffect(mine, lesson?.spec, level) { stage = -1 }

    Box(Modifier.fillMaxSize(), contentAlignment = Alignment.TopCenter) {
        LazyColumn(wide()) {
            item(key = "top") { Top("技能怎麼按", onBack) }
            if (book == null || lesson == null) {
                item(key = "none") { SaveCard(state.linkAlive(now), "技能教學跟任務攻略一起存在手機裡。") }
                return@LazyColumn
            }
            item(key = "pick") {
                Row(Modifier.padding(top = 12.dp), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    Picker("職業", lesson.job, book.all.distinctBy { it.cls }.map { it.cls to it.job }, Modifier.weight(1f)) {
                        cls = it
                        spec = ""
                    }
                    Picker("專精", lesson.name, specs.map { it.spec to it.name }, Modifier.weight(1f)) { spec = it }
                }
                if (lesson.how.isNotEmpty()) Text(lesson.how, style = MaterialTheme.typography.bodyLarge, modifier = Modifier.padding(top = 12.dp))
                SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth().padding(top = 12.dp)) {
                    listOf("照等級", "滿級打法", "為什麼").forEachIndexed { i, t ->
                        SegmentedButton(tab == i, { tab = i }, SegmentedButtonDefaults.itemShape(i, 3), modifier = Modifier.heightIn(min = 48.dp)) { Text(t) }
                    }
                }
            }
            when (tab) {
                0 -> {
                    val own = lesson.at(level ?: lesson.stages.first().from)
                    val at = if (stage in lesson.stages.indices) stage else own
                    val s = lesson.stages[at]
                    item(key = "level") {
                        Row(Modifier.fillMaxWidth().padding(top = 12.dp), verticalAlignment = Alignment.CenterVertically) {
                            Step("上一段", at > 0) { stage = at - 1 }
                            Column(Modifier.weight(1f).widthIn(min = 80.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                                Text(s.levels, style = MaterialTheme.typography.titleMedium, textAlign = TextAlign.Center)
                                if (level != null && at == own) Text("你現在 $level 級", style = MaterialTheme.typography.bodyMedium, color = Flag.Green)
                            }
                            Step("下一段", at < lesson.stages.lastIndex) { stage = at + 1 }
                        }
                        if (s.tip.isNotEmpty()) Text(s.tip, style = MaterialTheme.typography.bodyLarge, color = Flag.Yellow, modifier = Modifier.padding(top = 12.dp))
                        Quiet("從上到下就是順序：最上面的好了就先按，還在冷卻才往下按。", Modifier.padding(top = 12.dp))
                    }
                    moves("補血", s.heal)
                    moves(if (lesson.heals) "沒人掉血時" else "打一隻怪", s.one)
                    moves("怪很多", s.many)
                    moves("保命、打斷、趕路", s.safe, ordered = false)
                }
                1 -> if (lesson.top.isEmpty()) item(key = "notop") { EmptyNote("這個專精還沒有滿級打法。", Modifier.padding(top = 16.dp)) } else tips(lesson.top)
                else -> tips(book.why)
            }
            item(key = "end") { Spacer(Modifier.height(24.dp)) }
        }
    }
}

@Composable
private fun Step(text: String, on: Boolean, onClick: () -> Unit) =
    OutlinedButton(onClick = onClick, enabled = on, modifier = Modifier.heightIn(min = 48.dp)) { Text(text, maxLines = 1) }

private fun LazyListScope.moves(title: String, l: List<LessonMove>, ordered: Boolean = true) {
    if (l.isEmpty()) return
    item(key = title) { SectionTitle(title) }
    itemsIndexed(l, key = { i, _ -> "$title $i" }) { i, m ->
        val type = MaterialTheme.typography
        Row(Modifier.fillMaxWidth().padding(vertical = 8.dp)) {
            if (ordered) Text("${i + 1}", style = type.titleMedium, color = Flag.Blue, modifier = Modifier.widthIn(min = 28.dp))
            Column(Modifier.weight(1f)) {
                Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text(m.name, style = type.titleMedium)
                    if (m.fresh) Text("剛學會", style = type.bodyMedium, color = Flag.Green)
                }
                if (m.why.isNotEmpty()) Quiet(m.why, Modifier.padding(top = 2.dp))
            }
        }
    }
}
