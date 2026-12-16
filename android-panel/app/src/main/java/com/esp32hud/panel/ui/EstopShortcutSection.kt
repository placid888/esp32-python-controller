package com.esp32hud.panel.ui

import android.os.Build
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import com.esp32hud.panel.EstopShortcut

/** 系統頁：說明不開 App 的急停入口，Android 13 以上可一鍵把磚加進快速設定 */
@Composable
fun EstopShortcutSection() {
    val ctx = LocalContext.current
    var result by remember { mutableStateOf<String?>(null) }
    SectionTitle("不開 App 急停")
    Column {
        Text(
            "連線服務開著時，常駐通知上有「緊急停止」按鈕，鎖定畫面也看得到。" +
                "也可以把「緊急停止」磚加進快速設定，下拉通知列就能按，不用解鎖。",
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        if (Build.VERSION.SDK_INT >= 33) {
            FilledTonalButton(
                onClick = { EstopShortcut.requestAddTile(ctx) { result = it } },
                modifier = Modifier.padding(top = 8.dp).heightIn(min = 48.dp),
            ) { Text("加入快速設定") }
        } else {
            Text(
                "這支手機的系統版本要手動加：下拉通知列 → 編輯（鉛筆圖示）→ 把「緊急停止」拖進來。",
                style = MaterialTheme.typography.bodyMedium,
                modifier = Modifier.padding(top = 8.dp),
            )
        }
        result?.let {
            Text(it, style = MaterialTheme.typography.bodyMedium, modifier = Modifier.padding(top = 4.dp))
        }
        Text(
            "鎖定畫面看不到通知按鈕時，到手機的通知設定把本 App 的「副屏連線」設為可在鎖定畫面顯示。",
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.padding(top = 8.dp),
        )
    }
}
