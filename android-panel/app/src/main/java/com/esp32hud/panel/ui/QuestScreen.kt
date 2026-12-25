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
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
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
import com.esp32hud.panel.QuestRow
import kotlinx.coroutines.delay

/** 身上的任務，或用名稱找任何任務：點一下就在 S31 顯示要做什麼、去哪裡；按「閱讀」在手機上看 */
@Composable
fun QuestTab(now: Long) {
    val state by PanelRepository.state.collectAsStateWithLifecycle()
    val alive = state.linkAlive(now)
    val q = state.quests
    var waited by remember { mutableStateOf(false) }
    var text by rememberSaveable { mutableStateOf("") }
    val query = text.trim()
    val found = state.questFound?.takeIf { it.query == query }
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
        !alive -> "還沒連上主控台。"
        q == null && waited -> "這版主控台還不能從手機挑任務，請更新主控台。"
        q == null -> "正在拿任務清單…"
        q.why.isNotBlank() -> q.why
        q.rows.isEmpty() -> "還沒有任務資料。請開著魔獸並登入角色，任務會自己傳過來；戰鬥中會先暫停。"
        else -> null
    }
    val ok = alive && q != null && q.why.isBlank()

    // 正在手機上看的任務；最後一個是現在這頁，返回就回前一個
    var reading by rememberSaveable { mutableStateOf(longArrayOf()) }
    val list = rememberLazyListState()
    val current = reading.lastOrNull()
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
        item(key = "find") { SearchBox(text) { text = it.take(60) } }
        if (query.isNotEmpty()) {
            item(key = "found") {
                val tip = when {
                    !alive -> "還沒連上主控台。"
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
                QuestLine(r, showing = r.id == q?.now, enabled = ok, mine = r.id in found?.mine.orEmpty(), canRead = alive, onRead = { read(r) })
                HorizontalDivider(color = MaterialTheme.colorScheme.surfaceContainerHigh)
            }
            item(key = "end") { Spacer(Modifier.height(24.dp)) }
            return@LazyColumn
        }
        item(key = "head") {
            val count = q?.rows?.size ?: 0
            SectionTitle(if (count > 0) "身上的任務（$count）" else "身上的任務")
            if (note != null) EmptyNote(note)
            else Text(
                "點任務會顯示到 S31，按「閱讀」在手機上看。",
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(bottom = 4.dp),
            )
        }
        items(q?.rows.orEmpty(), key = { it.id }) { r ->
            QuestLine(r, showing = r.id == q?.now, enabled = ok, canRead = alive, onRead = { read(r) })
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
private fun QuestLine(r: QuestRow, showing: Boolean, enabled: Boolean, mine: Boolean = false, canRead: Boolean, onRead: () -> Unit) {
    Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.fillMaxWidth()) {
        Column(
            Modifier
                .weight(1f)
                .clickable(enabled = enabled, role = Role.Button, onClickLabel = "在 S31 顯示") {
                    PanelRepository.remote("quest", r.id.toString())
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
        TextButton(
            onClick = onRead,
            enabled = canRead,
            modifier = Modifier.heightIn(min = 48.dp).semantics { contentDescription = "在手機上看「${r.title}」的攻略" },
        ) { Text("閱讀") }
    }
}
