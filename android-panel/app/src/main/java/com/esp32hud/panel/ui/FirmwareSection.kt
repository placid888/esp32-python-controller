package com.esp32hud.panel.ui

import androidx.activity.ComponentActivity
import androidx.activity.compose.LocalActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.lifecycle.ViewModelProvider
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.esp32hud.panel.FirmwareClient
import com.esp32hud.panel.FirmwareStep
import com.esp32hud.panel.FirmwareUi
import com.esp32hud.panel.FirmwareViewModel

/** 用手機更新 S31；ready＝已經填好位址和配對碼（在「S31 攻略」填） */
@Composable
fun FirmwareSection(ready: Boolean) {
    val activity = LocalActivity.current as? ComponentActivity ?: return
    // 掛在整個畫面上，切到別的分頁也會繼續更新
    val vm = remember(activity) { ViewModelProvider(activity)[FirmwareViewModel::class.java] }
    val ui by vm.ui.collectAsStateWithLifecycle()
    var confirm by remember { mutableStateOf(false) }
    val pick = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { if (it != null) vm.pick(it) }

    SectionTitle("S31 韌體更新")
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        ui.board?.let { TowerRow("S31 目前", it.version, MaterialTheme.colorScheme.onSurface) }
        ui.file?.let { TowerRow("要更新成", "${it.version}（${FirmwareClient.mb(it.bytes.size)}）", MaterialTheme.colorScheme.onSurface) }
        val same = ui.file != null && ui.file?.built == ui.board?.built
        if (same && !ui.busy) Small("S31 已經是這個檔案的版本，不用再更新。")

        if (ui.busy) {
            Progress(ui)
        } else if (same) {
            FilledTonalButton(onClick = vm::forget, modifier = Modifier.fillMaxWidth().heightIn(min = 52.dp)) { Text("好，不更新") }
            OutlinedButton(
                onClick = { confirm = true },
                enabled = ready,
                modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp),
            ) { Text("還是要重新更新") }
        } else if (ui.file != null) {
            Button(
                onClick = { confirm = true },
                enabled = ready,
                modifier = Modifier.fillMaxWidth().heightIn(min = 52.dp),
            ) { Text("開始更新") }
            OutlinedButton(onClick = vm::forget, modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp)) { Text("不更新") }
        } else {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedButton(onClick = vm::check, enabled = ready, modifier = Modifier.weight(1f).heightIn(min = 52.dp)) { Text("看目前版本") }
                FilledTonalButton(
                    onClick = { pick.launch(arrayOf("*/*")) },
                    enabled = ready,
                    modifier = Modifier.weight(1f).heightIn(min = 52.dp),
                ) { Text("選更新檔") }
            }
        }
        if (ui.message.isNotBlank() && !ui.busy) {
            Text(
                ui.message,
                style = MaterialTheme.typography.bodyMedium,
                color = if (ui.error) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.primary,
                modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite },
            )
        }
        Small(
            if (ready) "更新檔是 .bin，可以直接從 Google 雲端硬碟選。更新失敗時，板子會自己用回原本的版本。"
            else "先按上面的「傳攻略到板子」，填好 S31 的位址和配對碼。"
        )
    }

    val file = ui.file
    if (confirm && file != null) {
        AlertDialog(
            onDismissRequest = { confirm = false },
            title = { Text("把 S31 更新到 ${file.version}？") },
            text = { Text("大約 1 分鐘。這段時間 S31 不會送按鍵，也不顯示畫面，請先離開戰鬥。更新時不要拔 S31 的電源，也不要關掉這個 App。") },
            confirmButton = {
                TextButton(onClick = {
                    confirm = false
                    vm.start()
                }) { Text("更新") }
            },
            dismissButton = { TextButton(onClick = { confirm = false }) { Text("取消") } },
        )
    }
}

@Composable
private fun Progress(ui: FirmwareUi) {
    val text = when (ui.step) {
        FirmwareStep.SENDING -> "正在傳送 ${ui.percent}%"
        FirmwareStep.WRITING -> "S31 正在寫入，請不要拔電"
        FirmwareStep.RESTARTING -> "S31 正在重新開機"
        FirmwareStep.VERIFYING -> "新版已開機，正在確認連線穩定（約 20 秒）"
        else -> "正在連 S31…"
    }
    Text(
        text,
        style = MaterialTheme.typography.bodyLarge,
        // 百分比一直變，不要每次都唸
        modifier = if (ui.step == FirmwareStep.SENDING) Modifier else Modifier.semantics { liveRegion = LiveRegionMode.Polite },
    )
    if (ui.step == FirmwareStep.SENDING) {
        LinearProgressIndicator(progress = { ui.percent / 100f }, modifier = Modifier.fillMaxWidth().padding(vertical = 4.dp))
    } else {
        LinearProgressIndicator(modifier = Modifier.fillMaxWidth().padding(vertical = 4.dp))
    }
}

@Composable
private fun Small(text: String) {
    Text(text, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
}
