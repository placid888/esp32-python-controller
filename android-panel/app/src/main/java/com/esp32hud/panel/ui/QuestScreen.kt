package com.esp32hud.panel.ui

import android.content.Intent
import android.net.Uri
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
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.esp32hud.panel.PanelRepository
import com.esp32hud.panel.QuestRow
import kotlinx.coroutines.delay

/** 身上的任務：點一下就在 S31 顯示要做什麼、去哪裡 */
@Composable
fun QuestTab(now: Long) {
    val state by PanelRepository.state.collectAsStateWithLifecycle()
    val alive = state.linkAlive(now)
    val q = state.quests
    var waited by remember { mutableStateOf(false) }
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

    LazyColumn(Modifier.fillMaxSize().padding(horizontal = 16.dp)) {
        item(key = "head") {
            val count = q?.rows?.size ?: 0
            SectionTitle(if (count > 0) "身上的任務（$count）" else "身上的任務")
            if (note != null) EmptyNote(note)
            else Text(
                "點任務，S31 就會顯示要做什麼、去哪裡。",
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(bottom = 4.dp),
            )
        }
        items(q?.rows.orEmpty(), key = { it.id }) { r ->
            QuestLine(r, showing = r.id == q?.now, enabled = ok)
            HorizontalDivider(color = MaterialTheme.colorScheme.surfaceContainerHigh)
        }
        item(key = "end") { Spacer(Modifier.height(24.dp)) }
    }
}

@Composable
private fun QuestLine(r: QuestRow, showing: Boolean, enabled: Boolean) {
    val context = LocalContext.current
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
            onClick = { runCatching { context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(r.webUrl))) } },
            modifier = Modifier.heightIn(min = 48.dp).semantics { contentDescription = "用瀏覽器看「${r.title}」的網頁攻略" },
        ) { Text("網頁") }
    }
}
