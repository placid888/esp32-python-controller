package com.esp32hud.panel.ui

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.Edit
import androidx.compose.material.icons.filled.Image
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Checkbox
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.esp32hud.panel.EspWake
import com.esp32hud.panel.GuideFit
import com.esp32hud.panel.GuideKind
import com.esp32hud.panel.GuideLayout
import com.esp32hud.panel.GuidePage
import com.esp32hud.panel.GuideTextSize
import com.esp32hud.panel.GuideUi
import com.esp32hud.panel.GuideViewModel
import com.esp32hud.panel.PanelRepository
import com.esp32hud.panel.PrefsStore
import com.esp32hud.panel.ReadyPage

/** 傳攻略到 S31：挑內容 → 看預覽 → 傳送；下面列出板子上已有的頁 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun GuideScreen(vm: GuideViewModel, onBack: () -> Unit) {
    val ui by vm.ui.collectAsStateWithLifecycle()
    val prefs by PanelRepository.prefs.collectAsStateWithLifecycle()
    val known = prefs.wakerHost.isNotBlank() && PrefsStore.isValidPair(prefs.guideCode)
    var editing by rememberSaveable { mutableStateOf(false) }
    var ask by remember { mutableStateOf<Ask?>(null) }
    val snack = remember { SnackbarHostState() }
    val pick = rememberLauncherForActivityResult(ActivityResultContracts.PickMultipleVisualMedia(GuideLayout.MAX_PAGES)) {
        if (it.isNotEmpty()) vm.setImages(it)
    }
    val busy = ui.sending != null

    LaunchedEffect(ui.notice) {
        if (ui.notice.isNotBlank()) {
            snack.showSnackbar(ui.notice)
            vm.noticeShown()
        }
    }
    LaunchedEffect(ui.badCode) { if (ui.badCode) editing = true }

    Scaffold(
        modifier = Modifier.imePadding(),
        topBar = {
            TopAppBar(
                title = { Text("S31 攻略") },
                navigationIcon = {
                    IconButton(onClick = onBack) { Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = "返回") }
                },
            )
        },
        snackbarHost = { SnackbarHost(snack) },
        bottomBar = { if (ui.pages.isNotEmpty()) SendBar(ui, known, vm) },
    ) { pad ->
        LazyColumn(Modifier.fillMaxSize().padding(pad).padding(horizontal = 16.dp)) {
            item(key = "board") {
                if (!known || editing) {
                    BoardForm(
                        host = prefs.wakerHost,
                        code = prefs.guideCode,
                        ui = ui,
                        canCancel = known,
                        onFind = vm::find,
                        onCancel = { editing = false },
                        onSave = { h, c ->
                            editing = false
                            vm.saveBoard(h, c)
                        },
                    )
                } else {
                    BoardLine(ui, prefs.wakerHost, onRetry = vm::refresh, onEdit = { editing = true })
                }
            }
            item(key = "source") {
                SectionTitle("要傳的內容", trailing = {
                    if (ui.kind != GuideKind.NONE) TextButton(onClick = vm::clear, enabled = !busy) { Text("清掉重選") }
                })
                if (ui.kind == GuideKind.NONE) {
                    SourceButtons(
                        onImages = { pick.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly)) },
                        onText = { vm.setText("") },
                    )
                }
            }
            if (ui.kind == GuideKind.TEXT) item(key = "text") {
                OutlinedTextField(
                    value = ui.text,
                    onValueChange = vm::setText,
                    enabled = !busy,
                    label = { Text("攻略文字") },
                    minLines = 4,
                    maxLines = 10,
                    modifier = Modifier.fillMaxWidth(),
                )
                if (GuideLayout.isOnlyUrl(ui.text)) {
                    Note("這只是一個網址，板子打不開網頁。請把網頁內容複製成文字，或截圖後分享圖片。", warn = true)
                }
                Text("字的大小", style = MaterialTheme.typography.titleSmall, modifier = Modifier.padding(top = 12.dp, bottom = 4.dp))
                Choice(GuideTextSize.entries, ui.size, !busy, { it.label }, vm::setSize)
            }
            if (ui.kind == GuideKind.IMAGES) item(key = "fit") {
                Choice(GuideFit.entries, ui.fit, !busy, { it.label }, vm::setFit)
                Note(
                    when (ui.fit) {
                        GuideFit.AUTO -> "長的圖分成好幾頁，其他的整張顯示。"
                        GuideFit.FILL -> "字比較大；高度超過螢幕就分頁。"
                        GuideFit.WHOLE -> "一張圖放一頁；長的圖字會變很小。"
                    }
                )
            }
            if (ui.kind != GuideKind.NONE) item(key = "pages") { Preview(ui, busy, vm::removePage) }

            val board = ui.board
            if (known && board != null) {
                item(key = "stored") {
                    SectionTitle("板子上的攻略（${board.pages.size}／${board.max} 頁）", trailing = {
                        if (board.pages.isNotEmpty()) {
                            TextButton(onClick = { ask = Ask(null, board.pages.size) }, enabled = !busy && !ui.boardBusy) { Text("全部刪除") }
                        }
                    })
                    if (board.pages.isEmpty()) EmptyNote("還沒有攻略。傳過去的頁會存在板子裡，重開機也還在。")
                }
                itemsIndexed(board.pages, key = { _, p -> p.id }) { i, p ->
                    StoredRow(i + 1, p, enabled = !busy && !ui.boardBusy) { ask = Ask(p, 1) }
                }
            }
            item(key = "end") { Spacer(Modifier.height(24.dp)) }
        }
    }

    ask?.let { a ->
        AlertDialog(
            onDismissRequest = { ask = null },
            title = { Text(if (a.page == null) "刪除全部 ${a.count} 頁？" else "刪除這一頁？") },
            text = {
                Text(
                    if (a.page == null) "板子上的攻略會全部清空，不能復原。"
                    else "「${a.page.title.ifBlank { "沒有標題" }}」會從板子刪除，不能復原。"
                )
            },
            confirmButton = {
                TextButton(onClick = {
                    vm.delete(a.page?.id)
                    ask = null
                }) { Text("刪除", color = MaterialTheme.colorScheme.error) }
            },
            dismissButton = { TextButton(onClick = { ask = null }) { Text("取消") } },
        )
    }
}

/** 要刪哪一頁；page 為 null 是全部 */
private class Ask(val page: GuidePage?, val count: Int)

@Composable
private fun SourceButtons(onImages: () -> Unit, onText: () -> Unit) {
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        FilledTonalButton(onClick = onImages, modifier = Modifier.weight(1f).heightIn(min = 52.dp)) {
            Icon(Icons.Filled.Image, contentDescription = null, Modifier.size(20.dp))
            Text("選圖片", Modifier.padding(start = 8.dp))
        }
        FilledTonalButton(onClick = onText, modifier = Modifier.weight(1f).heightIn(min = 52.dp)) {
            Icon(Icons.Filled.Edit, contentDescription = null, Modifier.size(20.dp))
            Text("打文字", Modifier.padding(start = 8.dp))
        }
    }
    Note("在相簿、瀏覽器或 LINE 按「分享」，選「戰術副屏（S31 攻略）」也會來到這裡。長截圖會自動分頁。")
}

@Composable
private fun BoardLine(ui: GuideUi, host: String, onRetry: () -> Unit, onEdit: () -> Unit) {
    val failed = ui.boardError.isNotBlank()
    Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.fillMaxWidth().heightIn(min = 56.dp)) {
        Text(
            when {
                failed -> ui.boardError
                ui.board == null -> "正在連板子 $host…"
                else -> "已連上板子 $host"
            },
            style = MaterialTheme.typography.bodyMedium,
            color = if (failed) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.weight(1f),
        )
        if (ui.boardBusy) CircularProgressIndicator(Modifier.padding(horizontal = 12.dp).size(20.dp), strokeWidth = 2.dp)
        if (failed) TextButton(onClick = onRetry) { Text("重試") }
        TextButton(onClick = onEdit) { Text("改設定") }
    }
}

@Composable
private fun BoardForm(
    host: String,
    code: String,
    ui: GuideUi,
    canCancel: Boolean,
    onFind: () -> Unit,
    onCancel: () -> Unit,
    onSave: (String, String) -> Unit,
) {
    // 自動找到板子時 host 會變，欄位跟著更新
    var h by rememberSaveable(host) { mutableStateOf(host) }
    var c by rememberSaveable(code) { mutableStateOf(code) }
    val ip = EspWake.hostOf(h)
    Surface(
        color = MaterialTheme.colorScheme.surfaceContainer,
        shape = RoundedCornerShape(12.dp),
        modifier = Modifier.fillMaxWidth().padding(top = 8.dp),
    ) {
        Column(Modifier.padding(16.dp)) {
            Text("連接板子", style = MaterialTheme.typography.titleMedium)
            Text(
                "配對碼是板子主畫面上的 6 位數字，只要輸入一次。",
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(top = 4.dp),
            )
            OutlinedTextField(
                value = c,
                onValueChange = { v -> c = v.filter { it in '0'..'9' }.take(6) },
                singleLine = true,
                isError = ui.badCode && c == code,
                label = { Text("配對碼") },
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                modifier = Modifier.fillMaxWidth().padding(top = 12.dp),
            )
            Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.padding(top = 8.dp)) {
                OutlinedTextField(
                    value = h,
                    onValueChange = { h = it.trim() },
                    singleLine = true,
                    isError = h.isNotEmpty() && ip == null,
                    label = { Text("板子 IP") },
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
                    modifier = Modifier.weight(1f),
                )
                Spacer(Modifier.width(8.dp))
                OutlinedButton(onClick = onFind, enabled = !ui.boardBusy, modifier = Modifier.heightIn(min = 52.dp)) {
                    Text(if (ui.boardBusy) "尋找中…" else "自動找")
                }
            }
            if (ui.boardError.isNotBlank()) {
                Text(
                    ui.boardError,
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.error,
                    modifier = Modifier.padding(top = 8.dp),
                )
            }
            Row(horizontalArrangement = Arrangement.End, modifier = Modifier.fillMaxWidth().padding(top = 12.dp)) {
                if (canCancel) TextButton(onClick = onCancel, modifier = Modifier.heightIn(min = 48.dp)) { Text("取消") }
                Spacer(Modifier.width(8.dp))
                FilledTonalButton(
                    onClick = { ip?.let { onSave(it, c) } },
                    enabled = ip != null && PrefsStore.isValidPair(c),
                    modifier = Modifier.heightIn(min = 48.dp),
                ) { Text("儲存") }
            }
        }
    }
}

@Composable
private fun Preview(ui: GuideUi, busy: Boolean, onRemove: (Int) -> Unit) {
    Column(Modifier.padding(top = 12.dp)) {
        if (ui.pages.isNotEmpty()) {
            LazyRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                itemsIndexed(ui.pages, key = { _, p -> p.key }) { i, p ->
                    PageCard(p, i + 1, ui.pages.size, !busy) { onRemove(p.key) }
                }
            }
        }
        if (ui.preparing) {
            Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.padding(top = 8.dp)) {
                CircularProgressIndicator(Modifier.size(20.dp), strokeWidth = 2.dp)
                Text("正在排版…", style = MaterialTheme.typography.bodyMedium, modifier = Modifier.padding(start = 12.dp))
            }
        }
        if (ui.prepareError.isNotBlank()) Note(ui.prepareError, warn = true)
    }
}

@Composable
private fun PageCard(p: ReadyPage, n: Int, total: Int, enabled: Boolean, onRemove: () -> Unit) {
    Column(Modifier.width(240.dp)) {
        Image(
            p.thumb,
            contentDescription = "第 $n 頁預覽",
            modifier = Modifier.fillMaxWidth().aspectRatio(1024f / 600f).clip(RoundedCornerShape(8.dp)),
        )
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(
                "$n／$total",
                style = MaterialTheme.typography.labelLarge,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.weight(1f).padding(start = 4.dp),
            )
            IconButton(onClick = onRemove, enabled = enabled) { Icon(Icons.Filled.Close, contentDescription = "不要傳第 $n 頁") }
        }
    }
}

@Composable
private fun StoredRow(n: Int, p: GuidePage, enabled: Boolean, onDelete: () -> Unit) {
    Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.fillMaxWidth().heightIn(min = 56.dp)) {
        Text(
            "$n",
            style = MaterialTheme.typography.titleMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.width(36.dp),
        )
        Text(
            p.title.ifBlank { "沒有標題" },
            style = MaterialTheme.typography.bodyLarge,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f),
        )
        IconButton(onClick = onDelete, enabled = enabled) { Icon(Icons.Filled.Delete, contentDescription = "刪除第 $n 頁") }
    }
}

/** 底部傳送列：這一頁唯一的主要動作 */
@Composable
private fun SendBar(ui: GuideUi, known: Boolean, vm: GuideViewModel) {
    val sending = ui.sending
    val stored = ui.board?.pages?.size ?: 0
    Surface(color = MaterialTheme.colorScheme.surfaceContainer) {
        Column(
            Modifier
                .fillMaxWidth()
                .windowInsetsPadding(WindowInsets.navigationBars)
                .padding(horizontal = 16.dp, vertical = 8.dp),
        ) {
            if (ui.sendError.isNotBlank()) {
                Text(
                    ui.sendError,
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.error,
                    modifier = Modifier.padding(bottom = 8.dp),
                )
            }
            if (sending != null) {
                LinearProgressIndicator(
                    progress = { (sending.first - 1f) / sending.second },
                    modifier = Modifier.fillMaxWidth().padding(vertical = 8.dp),
                )
            } else if (stored > 0) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    modifier = Modifier
                        .fillMaxWidth()
                        .heightIn(min = 48.dp)
                        .toggleable(ui.replace, role = Role.Checkbox, onValueChange = { vm.setReplace(it) }),
                ) {
                    Checkbox(checked = ui.replace, onCheckedChange = null)
                    Text("換掉板子上原有的 $stored 頁", Modifier.padding(start = 12.dp), style = MaterialTheme.typography.bodyMedium)
                }
            }
            Button(
                onClick = vm::send,
                enabled = known && !ui.preparing && sending == null,
                modifier = Modifier.fillMaxWidth().heightIn(min = 52.dp),
            ) {
                Text(
                    when {
                        sending != null -> "正在傳第 ${sending.first}／${sending.second} 頁"
                        !known -> "先在上面填好配對碼"
                        else -> "傳送 ${ui.pages.size} 頁"
                    }
                )
            }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun <T> Choice(all: List<T>, now: T, enabled: Boolean, label: (T) -> String, onPick: (T) -> Unit) {
    SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
        all.forEachIndexed { i, v ->
            SegmentedButton(
                selected = v == now,
                onClick = { if (v != now) onPick(v) },
                enabled = enabled,
                shape = SegmentedButtonDefaults.itemShape(i, all.size),
                modifier = Modifier.heightIn(min = 48.dp),
            ) { Text(label(v), maxLines = 1) }
        }
    }
}

@Composable
private fun Note(text: String, warn: Boolean = false) {
    Text(
        text,
        style = MaterialTheme.typography.bodyMedium,
        color = if (warn) Flag.Yellow else MaterialTheme.colorScheme.onSurfaceVariant,
        modifier = Modifier.padding(top = 8.dp),
    )
}
