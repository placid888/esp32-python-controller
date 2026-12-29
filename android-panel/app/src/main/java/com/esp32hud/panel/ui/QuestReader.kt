package com.esp32hud.panel.ui

import android.content.Intent
import android.net.Uri
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.Button
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.esp32hud.panel.GuideBlock
import com.esp32hud.panel.PanelRepository
import com.esp32hud.panel.QuestBook
import com.esp32hud.panel.QuestNext
import com.esp32hud.panel.QuestPage
import com.esp32hud.panel.questWebUrl
import kotlinx.coroutines.delay

/** 在手機上看整份任務攻略；內容由主控台依編號送來，沒連線就看存在手機裡的 */
@Composable
fun QuestReader(id: Long, alive: Boolean, showing: Boolean, canShow: Boolean, onOpen: (Long) -> Unit, onBack: () -> Unit) {
    val state by PanelRepository.state.collectAsStateWithLifecycle()
    val context = LocalContext.current
    var noReply by remember(id) { mutableStateOf(false) }
    val live = state.questPage?.takeIf { it.id == id && it.complete }
    val book by QuestBook.status.collectAsStateWithLifecycle()
    // （哪一個任務, 內容）；還沒讀到是 null
    var kept by remember { mutableStateOf<Pair<Long, QuestPage?>?>(null) }
    val fromPhone = !alive || noReply
    LaunchedEffect(id, fromPhone, book.loaded, book.saved) {
        if (fromPhone && book.loaded) kept = id to QuestBook.page(id)
    }
    val page = live ?: kept?.takeIf { fromPhone && it.first == id }?.second
    BackHandler(onBack = onBack)
    // 每次打開都重拿，翻譯和進度才是新的；掉包就再要一次
    LaunchedEffect(id, alive) {
        noReply = false
        if (!alive) return@LaunchedEffect
        PanelRepository.quietRemote("qread", id.toString())
        repeat(4) {
            delay(1_200)
            if (PanelRepository.state.value.questPage?.let { it.id == id && it.complete } == true) return@LaunchedEffect
            PanelRepository.quietRemote("qread", id.toString())
        }
        delay(1_200)
        noReply = true
    }
    // 換任務要從頭看
    val list = key(id) { rememberLazyListState() }

    Box(Modifier.fillMaxSize(), contentAlignment = Alignment.TopCenter) {
        // 橫向時限制寬度，一行才不會太長
        LazyColumn(Modifier.widthIn(max = 720.dp).fillMaxSize().padding(horizontal = 16.dp), state = list) {
            item(key = "top") {
                // 往左移掉按鈕本身的內距，字才會和內文對齊
                TextButton(onClick = onBack, modifier = Modifier.padding(top = 4.dp).offset(x = (-12).dp).heightIn(min = 48.dp)) { Text("返回") }
                if (page != null && page.title.isNotBlank()) {
                    Text(page.title, style = MaterialTheme.typography.headlineSmall, modifier = Modifier.semantics { heading() })
                }
                FlowRow(
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    modifier = Modifier.padding(top = 12.dp, bottom = 8.dp),
                ) {
                    Button(
                        onClick = { PanelRepository.remote("quest", id.toString()) },
                        enabled = canShow,
                        modifier = Modifier.heightIn(min = 48.dp),
                    ) { Text(if (showing) "S31 顯示中" else "顯示到 S31") }
                    OutlinedButton(
                        onClick = { runCatching { context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(questWebUrl(id)))) } },
                        modifier = Modifier.heightIn(min = 48.dp),
                    ) { Text("網頁攻略") }
                }
                val tip = when {
                    page != null && live == null -> "這是存在手機裡的攻略，看不到你做到哪裡了。"
                    page != null -> page.why
                    fromPhone && book.on && kept?.first != id -> "正在讀取手機裡的攻略…"
                    fromPhone && book.saved -> "手機裡沒有這個任務的攻略，可以看網頁攻略。"
                    !alive -> "還沒連上主控台，拿不到攻略。可以先看網頁攻略。"
                    noReply -> "沒有收到攻略。請確認主控台已更新到最新版，或先看網頁攻略。"
                    else -> "正在拿攻略…"
                }
                if (tip.isNotBlank()) EmptyNote(tip, Modifier.padding(top = 16.dp))
            }
            items(page?.blocks.orEmpty()) { Block(it) }
            val next = page?.next.orEmpty()
            if (next.isNotEmpty()) {
                item(key = "next") { SectionTitle("接著可以做") }
                items(next, key = { it.id }) { n ->
                    NextLine(n) { onOpen(n.id) }
                    HorizontalDivider(color = MaterialTheme.colorScheme.surfaceContainerHigh)
                }
            }
            item(key = "end") { Spacer(Modifier.height(24.dp)) }
        }
    }
}

@Composable
private fun Block(b: GuideBlock) {
    val type = MaterialTheme.typography
    val normal = MaterialTheme.colorScheme.onSurface
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant
    when (b.kind) {
        'h' -> Line(b.text, type.titleMedium, Flag.Blue, 20.dp, Modifier.semantics { heading() })
        'g' -> Line(b.text, type.titleMedium, Flag.Green, 12.dp)
        // 升級路線說要不要接，字裡面已經寫明
        'm' -> Line(b.text, type.titleMedium, Flag.Green, 12.dp)
        'n' -> Line(b.text, type.titleMedium, Flag.Yellow, 12.dp)
        'y' -> Line(b.text, type.bodyLarge, Flag.Yellow, 2.dp)
        's' -> Line(b.text, type.bodyMedium, quiet, 4.dp)
        // 做完沒有用字寫出來，不只靠顏色
        'o', 'x' -> Row(Modifier.fillMaxWidth().padding(top = 8.dp), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            val done = b.kind == 'x'
            Text(if (done) "完成" else "還沒", style = type.bodyLarge, color = if (done) Flag.Green else Flag.Yellow)
            Text(b.text, style = type.bodyLarge, color = if (done) quiet else normal, modifier = Modifier.weight(1f))
        }
        else -> Line(b.text, type.bodyLarge, normal, 8.dp)
    }
}

@Composable
private fun Line(text: String, style: TextStyle, color: Color, gap: Dp, modifier: Modifier = Modifier) {
    Text(text, style = style, color = color, modifier = modifier.fillMaxWidth().padding(top = gap))
}

@Composable
private fun NextLine(n: QuestNext, onClick: () -> Unit) {
    Column(
        Modifier
            .fillMaxWidth()
            .clickable(role = Role.Button, onClickLabel = "看這個任務的攻略", onClick = onClick)
            .heightIn(min = 64.dp)
            .padding(vertical = 10.dp),
    ) {
        Text(n.title, style = MaterialTheme.typography.titleMedium)
        Text(
            listOf(n.note, n.from).filter { it.isNotBlank() }.joinToString("　"),
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.padding(top = 2.dp),
        )
    }
}
