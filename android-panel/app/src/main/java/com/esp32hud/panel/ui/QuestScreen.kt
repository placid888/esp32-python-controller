package com.esp32hud.panel.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.esp32hud.panel.PanelRepository
import com.esp32hud.panel.QuestBook
import com.esp32hud.panel.QuestFound
import com.esp32hud.panel.QuestRow
import com.esp32hud.panel.TradeBook
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import java.util.Locale

/**
 * 身上的任務，或用名稱找任何任務：點一下就在 S31 顯示要做什麼、去哪裡；按「閱讀」在手機上看。
 * 存進手機以後，沒連線也能找、能看。升級路線和技能教學從這裡進去。從別頁進來時給 [onLeave]，最外層才有返回
 */
@Composable
fun QuestTab(now: Long, onLeave: (() -> Unit)? = null) {
    val state by PanelRepository.state.collectAsStateWithLifecycle()
    val alive = state.linkAlive(now)
    val q = state.quests
    var waited by remember { mutableStateOf(false) }
    var text by rememberSaveable { mutableStateOf("") }
    val query = text.trim()
    val index by QuestBook.index.collectAsStateWithLifecycle()
    val routes by QuestBook.routes.collectAsStateWithLifecycle()
    val goods by TradeBook.saved.collectAsStateWithLifecycle()
    val me = goods.goods?.me
    val local = !alive && index != null
    val kept by produceState<QuestFound?>(null, query, local, index, routes, me) {
        value = null
        val i = index
        if (!local || i == null || query.isEmpty()) return@produceState
        delay(200)
        value = withContext(Dispatchers.Default) {
            val (n, l) = i.find(query, 30)
            QuestFound(query, n, l.map { QuestRow(it.id, it.title, it.zone, ready = false, done = 0, total = 0, take = routes?.verdict(it.id, me)?.first) }, me?.have.orEmpty().toSet())
        }
    }
    // 沒連線時列出上次連線時身上的任務
    val bag by produceState(emptyList<QuestRow>(), local, index, routes, me) {
        val i = index
        value = if (!local || i == null || me == null) emptyList() else withContext(Dispatchers.Default) {
            me.have.distinct().mapNotNull(i::get).map { QuestRow(it.id, it.title, it.zone, ready = false, done = 0, total = 0, take = routes?.verdict(it.id, me)?.first) }
        }
    }
    val found = if (local) kept else state.questFound?.takeIf { it.query == query }
    var noReply by remember { mutableStateOf(false) }
    // 停下來才送；沒回就再試，換了字會重新算
    LaunchedEffect(query, alive) {
        noReply = false
        if (query.isEmpty() || !alive) return@LaunchedEffect
        delay(350)
        repeat(4) {
            if (PanelRepository.state.value.questFound?.query == query) return@LaunchedEffect
            PanelRepository.quietRemote("qfind", query)
            delay(1_200)
        }
        noReply = PanelRepository.state.value.questFound?.query != query
    }
    // 開著這一頁才跟主控台要清單
    LaunchedEffect(alive) {
        var n = 0
        while (alive) {
            PanelRepository.quietRemote("quests")
            delay(if (n < 3) 1_000 else 3_000)
            n++
            if (n >= 5) waited = true
        }
    }
    val note = when {
        local && bag.isNotEmpty() -> null
        local -> "沒有記到身上的任務。連上主控台、開著魔獸時會記起來。"
        !alive -> "還沒連上主控台。"
        q == null && waited -> "這版主控台還不能從手機挑任務，請更新主控台。"
        q == null -> "正在拿任務清單…"
        q.why.isNotBlank() -> q.why
        q.rows.isEmpty() -> "還沒有任務資料。請開著魔獸並登入角色，任務會自己傳過來；戰鬥中會先暫停。"
        else -> null
    }
    val ok = alive && q != null && q.why.isBlank()
    val rows = if (local) bag else q?.rows.orEmpty()
    var extra by rememberSaveable { mutableStateOf("") }

    // 正在手機上看的任務；最後一個是現在這頁，返回就回前一個
    var reading by rememberSaveable { mutableStateOf(longArrayOf()) }
    val list = rememberLazyListState()
    val current = reading.lastOrNull()
    when (extra) {
        "way" -> return RouteTab(now) { extra = "" }
        "skill" -> return LessonTab(now) { extra = "" }
    }
    if (current != null) {
        QuestReader(
            id = current,
            alive = alive,
            showing = current == q?.now,
            canShow = ok,
            onOpen = { reading = reading + it },
            onBack = { reading = reading.copyOf(reading.size - 1) },
        )
        return
    }
    val read = { r: QuestRow -> reading = longArrayOf(r.id) }

    LazyColumn(Modifier.fillMaxSize().padding(horizontal = 16.dp), state = list) {
        item(key = "find") {
            if (onLeave != null) Top("任務攻略", onLeave)
            SearchBox(text) { text = it.take(60) }
        }
        if (query.isNotEmpty()) {
            item(key = "found") {
                val tip = when {
                    !alive && !local -> "還沒連上主控台，手機裡也還沒有存攻略。"
                    found == null && noReply -> "沒有收到結果。請確認主控台已更新到最新版。"
                    found == null -> "搜尋中…"
                    found.why.isNotBlank() -> found.why
                    found.rows.isEmpty() -> "找不到這個任務，試試只打名稱的一部分。"
                    else -> null
                }
                SectionTitle(if (found != null && found.total > 0) "找到的任務（${found.total}）" else "找到的任務")
                if (tip != null) EmptyNote(tip)
                else {
                    val more = found != null && found.total > found.rows.size
                    Text(
                        when {
                            local -> "點任務看攻略。這是存在手機裡的。"
                            q != null && q.why.isNotBlank() -> q.why
                            more -> "先列最相近的 ${found?.rows?.size} 個，多打幾個字可以縮小範圍。"
                            else -> "點任務會顯示到 S31，按「閱讀」在手機上看。"
                        },
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.padding(bottom = 4.dp),
                    )
                }
            }
            items(found?.rows.orEmpty(), key = { it.id }) { r ->
                QuestLine(r, showing = r.id == q?.now, enabled = ok, mine = r.id in found?.mine.orEmpty(), canRead = alive || local, local = local, onRead = { read(r) })
                HorizontalDivider(color = MaterialTheme.colorScheme.surfaceContainerHigh)
            }
            item(key = "end") { Spacer(Modifier.height(24.dp)) }
            return@LazyColumn
        }
        item(key = "more") {
            Spacer(Modifier.height(8.dp))
            Entry("升級路線", "照種族和職業，哪些任務一定要接、哪些不用接") { extra = "way" }
            Entry("技能怎麼按", "幾級學到什麼、先按哪一個、為什麼") { extra = "skill" }
            SaveCard(alive, "")
        }
        item(key = "head") {
            val count = rows.size
            SectionTitle(if (count > 0) "身上的任務（$count）" else "身上的任務")
            if (note != null) EmptyNote(note)
            else Text(
                if (local) "上次連線時身上的任務，點一下看攻略。" else "點任務會顯示到 S31，按「閱讀」在手機上看。",
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(bottom = 4.dp),
            )
        }
        items(rows, key = { it.id }) { r ->
            QuestLine(r, showing = !local && r.id == q?.now, enabled = ok, canRead = alive || local, local = local, onRead = { read(r) })
            HorizontalDivider(color = MaterialTheme.colorScheme.surfaceContainerHigh)
        }
        item(key = "end") { Spacer(Modifier.height(24.dp)) }
    }
}

@Composable
private fun SearchBox(text: String, onChange: (String) -> Unit) {
    val focus = LocalFocusManager.current
    val box = remember { FocusRequester() }
    OutlinedTextField(
        value = text,
        onValueChange = onChange,
        singleLine = true,
        label = { Text("搜尋任務攻略") },
        placeholder = { Text("任務名稱，還沒接的也可以") },
        trailingIcon = if (text.isEmpty()) null else ({ 
            // 清掉多半是要重打，游標留在框裡
            TextButton(onClick = { onChange(""); box.requestFocus() }, modifier = Modifier.heightIn(min = 48.dp)) { Text("清除") }
        }),
        keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
        keyboardActions = KeyboardActions(onSearch = { focus.clearFocus() }),
        modifier = Modifier.fillMaxWidth().padding(top = 12.dp).focusRequester(box),
    )
}

@Composable
private fun QuestLine(r: QuestRow, showing: Boolean, enabled: Boolean, mine: Boolean = false, canRead: Boolean, local: Boolean, onRead: () -> Unit) {
    Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.fillMaxWidth()) {
        Column(
            Modifier
                .weight(1f)
                .clickable(enabled = enabled || local, role = Role.Button, onClickLabel = if (local) "看攻略" else "在 S31 顯示") {
                    if (local) onRead() else PanelRepository.remote("quest", r.id.toString())
                }
                .heightIn(min = 64.dp)
                .padding(vertical = 10.dp),
        ) {
            Text(r.title, style = MaterialTheme.typography.titleMedium, maxLines = 2, overflow = TextOverflow.Ellipsis)
            Row(Modifier.padding(top = 2.dp)) {
                val (progress, color) = when {
                    r.ready -> "可以交了" to Flag.Green
                    r.total > 0 -> "完成 ${r.done}／${r.total}" to Flag.Yellow
                    mine -> "已經接了" to Flag.Green
                    else -> "" to Flag.Yellow
                }
                if (progress.isNotEmpty()) {
                    Text(progress, style = MaterialTheme.typography.bodyMedium, color = color, modifier = Modifier.padding(end = 12.dp))
                }
                r.take?.let { Text(it.text, style = MaterialTheme.typography.bodyMedium, color = it.color(), modifier = Modifier.padding(end = 12.dp)) }
                if (showing) {
                    Text("S31 顯示中", style = MaterialTheme.typography.bodyMedium, color = Flag.Blue, modifier = Modifier.padding(end = 12.dp))
                }
                Text(
                    r.zone,
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
        // 沒連線時整列就是閱讀
        if (!local) TextButton(
            onClick = onRead,
            enabled = canRead,
            modifier = Modifier.heightIn(min = 48.dp).semantics { contentDescription = "在手機上看「${r.title}」的攻略" },
        ) { Text("閱讀") }
    }
}

/** 把全部攻略存進手機：按一次就好，之後連上主控台會自己補新的 */
@Composable
internal fun SaveCard(alive: Boolean, about: String) {
    val s by QuestBook.status.collectAsStateWithLifecycle()
    var asking by rememberSaveable { mutableStateOf(false) }
    if (!s.loaded) return
    // 看得到這一塊才問電腦有多大
    DisposableEffect(Unit) {
        QuestBook.watching = true
        onDispose { QuestBook.watching = false }
    }
    val mb = if (s.size > 0) String.format(Locale.TAIWAN, "%.1f MB", s.size / 1_048_576.0) else ""
    Column(Modifier.fillMaxWidth().padding(top = 16.dp)) {
        when {
            s.on && s.saved -> Row(verticalAlignment = Alignment.CenterVertically) {
                Quiet("攻略已經存在手機裡，電腦沒開也能看。", Modifier.weight(1f))
                TextButton(onClick = { asking = true }, modifier = Modifier.heightIn(min = 48.dp)) { Text("刪除") }
            }
            s.on -> {
                val part = if (s.all > 0) s.got.toFloat() / s.all else 0f
                Text(
                    if (!alive) "還沒存完，連上主控台會接著存。" else if (s.all > 0) "正在存到手機，${(part * 100).toInt()}%" else "正在等電腦整理攻略，第一次要一兩分鐘…",
                    style = MaterialTheme.typography.bodyLarge,
                )
                LinearProgressIndicator(progress = { part }, modifier = Modifier.fillMaxWidth().padding(vertical = 12.dp))
                Quiet("可以先做別的事，不用停在這一頁。")
            }
            else -> {
                Text(
                    (about + "把全部任務攻略、升級路線和技能教學存進手機，電腦沒開也能看。按一次就好，之後連上電腦會自己補新的。"),
                    style = MaterialTheme.typography.bodyLarge,
                )
                if (s.full) Text("存不進手機，可能是空間不夠。清出空間再試一次。", style = MaterialTheme.typography.bodyMedium, color = Flag.Yellow, modifier = Modifier.padding(top = 8.dp))
                Button(onClick = { PanelRepository.keepQuests(true) }, enabled = alive && s.size > 0, modifier = Modifier.padding(top = 12.dp).heightIn(min = 48.dp)) {
                    Text(if (mb.isEmpty()) "存到手機" else "存到手機（約 $mb）")
                }
                if (!alive) Quiet("要先和電腦的主控台連上。", Modifier.padding(top = 8.dp))
                else if (s.size == 0L) Quiet("正在等電腦整理攻略。一直不能按的話，請確認主控台已更新到最新版。", Modifier.padding(top = 8.dp))
            }
        }
    }
    if (asking) AlertDialog(
        onDismissRequest = { asking = false },
        title = { Text("刪掉手機裡的攻略？") },
        text = { Text("沒連上電腦時就不能看任務攻略、升級路線和技能教學。之後可以再存一次。") },
        confirmButton = {
            TextButton(onClick = {
                asking = false
                PanelRepository.keepQuests(false)
            }) { Text("刪除") }
        },
        dismissButton = { TextButton(onClick = { asking = false }) { Text("取消") } },
    )
}
