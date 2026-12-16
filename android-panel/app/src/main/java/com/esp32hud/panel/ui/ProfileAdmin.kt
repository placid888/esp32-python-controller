package com.esp32hud.panel.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import com.esp32hud.panel.PanelRepository
import com.esp32hud.panel.PanelState
import org.json.JSONObject

private enum class ProfileOp { NEW, RENAME, DELETE }

/** 設定檔管理：複製目前的、改名、刪除。主控台會先備份；戰鬥或 UDP 連線中會拒絕並回覆原因 */
@Composable
fun ProfileAdminSection(state: PanelState) {
    var op by remember { mutableStateOf<ProfileOp?>(null) }
    val now = System.currentTimeMillis()
    val ok = state.linkAlive(now) && state.control.known && state.control.allowed
    val cur = state.currentProfile

    Spacer(Modifier.height(8.dp))
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        OutlinedButton(
            onClick = { op = ProfileOp.NEW },
            enabled = ok && cur.isNotBlank(),
            modifier = Modifier.weight(1f).heightIn(min = 52.dp),
        ) { Text("複製") }
        OutlinedButton(
            onClick = { op = ProfileOp.RENAME },
            enabled = ok && cur.isNotBlank(),
            modifier = Modifier.weight(1f).heightIn(min = 52.dp),
        ) { Text("改名") }
        OutlinedButton(
            onClick = { op = ProfileOp.DELETE },
            enabled = ok && state.profiles.size > 1,
            modifier = Modifier.weight(1f).heightIn(min = 52.dp),
        ) { Text("刪除", color = if (ok && state.profiles.size > 1) Flag.Red else MaterialTheme.colorScheme.onSurfaceVariant) }
    }
    Text(
        if (ok) "以上操作針對目前使用中的「$cur」。主控台修改前會自動備份；戰鬥中或 UDP 已連線時會拒絕，請先到「工具 → 主機」中斷。"
        else "需要連上主控台並開放手機遙控才能管理設定檔。",
        style = MaterialTheme.typography.labelMedium,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        modifier = Modifier.padding(top = 6.dp),
    )

    when (op) {
        ProfileOp.NEW, ProfileOp.RENAME -> {
            val isNew = op == ProfileOp.NEW
            var name by remember(op) { mutableStateOf(if (isNew) "$cur 複本" else cur) }
            val err = profileNameError(name, state.profiles, if (isNew) null else cur)
            AlertDialog(
                onDismissRequest = { op = null },
                title = { Text(if (isNew) "複製「$cur」" else "改名「$cur」") },
                text = {
                    Column {
                        OutlinedTextField(
                            value = name,
                            onValueChange = { name = it.take(64) },
                            label = { Text("新名稱") },
                            singleLine = true,
                            isError = err != null,
                            modifier = Modifier.fillMaxWidth(),
                        )
                        err?.let { Text(it, color = Flag.Red, style = MaterialTheme.typography.labelMedium) }
                    }
                },
                confirmButton = {
                    TextButton(enabled = err == null, onClick = {
                        val o = JSONObject().put("op", if (isNew) "new" else "rename").put("name", name)
                        if (!isNew) o.put("from", cur)
                        PanelRepository.remote("prof_admin", o.toString())
                        op = null
                    }) { Text(if (isNew) "複製" else "改名") }
                },
                dismissButton = { TextButton(onClick = { op = null }) { Text("取消") } },
            )
        }
        ProfileOp.DELETE -> AlertDialog(
            onDismissRequest = { op = null },
            title = { Text("刪除「$cur」？") },
            text = { Text("刪除後改用清單中的第一個設定檔。主控台會先備份，可在主控台的備份還原找回。") },
            confirmButton = {
                TextButton(onClick = {
                    PanelRepository.remote("prof_admin", JSONObject().put("op", "del").put("name", cur).toString())
                    op = null
                }) { Text("刪除", color = Flag.Red) }
            },
            dismissButton = { TextButton(onClick = { op = null }) { Text("取消") } },
        )
        null -> {}
    }
}

/** 與主控台 validate_profile_name 相同的規則；[self] 是改名時原本的名稱 */
fun profileNameError(name: String, existing: List<String>, self: String?): String? = when {
    name.isBlank() -> "名稱不能空白"
    name != name.trim() -> "名稱前後不能有空白"
    name.length > 64 -> "名稱最多 64 字"
    name.any { it.code < 32 } -> "名稱不能有控制字元"
    name == self -> "名稱沒有改變"
    name in existing -> "名稱已存在"
    else -> null
}
