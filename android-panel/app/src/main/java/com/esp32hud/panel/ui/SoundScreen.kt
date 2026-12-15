package com.esp32hud.panel.ui

import android.widget.Toast
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.MoreVert
import androidx.compose.material.icons.outlined.PlayArrow
import androidx.compose.material.icons.automirrored.outlined.VolumeDown
import androidx.compose.material.icons.automirrored.outlined.VolumeUp
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Slider
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.esp32hud.panel.PanelRepository
import com.esp32hud.panel.SfxEvent
import com.esp32hud.panel.SoundBoard
import kotlin.math.roundToInt

/** 系統 → 音效：總開關、音量、每個事件的開關／試聽／自選音檔 */
@Composable
fun SoundTab() {
    val prefs by PanelRepository.prefs.collectAsStateWithLifecycle()
    val context = LocalContext.current
    var picking by remember { mutableStateOf<SfxEvent?>(null) }
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        val e = picking
        picking = null
        if (uri != null && e != null) {
            val err = SoundBoard.setCustom(context, e, uri)
            Toast.makeText(context, err ?: "「${e.label}」改用你選的音檔", Toast.LENGTH_SHORT).show()
            if (err == null) SoundBoard.preview(e)
        }
    }
    // 拖動中只改畫面，放開才存
    var vol by remember(prefs.sfxVolume) { mutableFloatStateOf(prefs.sfxVolume.toFloat()) }

    LazyColumn(Modifier.fillMaxSize()) {
        item(key = "game_feed") { GameFeedSection() }
        item {
            SectionTitle("提醒音效", Modifier.padding(horizontal = 16.dp))
            PrefSwitch("音效", "提醒與回饋音效（音量跟著手機媒體音量）", prefs.sfx) { on ->
                PanelRepository.updatePrefs { it.copy(sfx = on) }
            }
            Row(Modifier.padding(horizontal = 16.dp), verticalAlignment = Alignment.CenterVertically) {
                Icon(Icons.AutoMirrored.Outlined.VolumeDown, contentDescription = null, tint = MaterialTheme.colorScheme.onSurfaceVariant)
                Slider(
                    value = vol,
                    onValueChange = { vol = it },
                    onValueChangeFinished = {
                        val v = vol.roundToInt()
                        PanelRepository.updatePrefs { it.copy(sfxVolume = v) }
                        SoundBoard.preview(SfxEvent.CATCH)
                    },
                    valueRange = 0f..100f,
                    enabled = prefs.sfx,
                    modifier = Modifier.weight(1f).padding(horizontal = 8.dp),
                )
                Icon(Icons.AutoMirrored.Outlined.VolumeUp, contentDescription = null, tint = MaterialTheme.colorScheme.onSurfaceVariant)
                Text("${vol.roundToInt()}", style = MaterialTheme.typography.labelLarge, modifier = Modifier.width(40.dp).padding(start = 8.dp))
            }
            Text(
                "內建音效都是 App 自己合成的。想用其他聲音（例如你自己錄的遊戲提示音），點右邊 ⋮ 選手機裡的音檔；檔案只存在這支手機，建議幾秒內的短音效、上限 3 MB。",
                style = MaterialTheme.typography.labelMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
            )
        }
        SfxEvent.entries.groupBy { it.group }.forEach { (group, events) ->
            item(key = "g_$group") { SectionTitle(group, Modifier.padding(horizontal = 16.dp)) }
            items(events, key = { it.id }) { e ->
                SoundRow(
                    e = e,
                    enabled = prefs.sfxEnabled(e),
                    master = prefs.sfx,
                    custom = prefs.sfxCustom[e.id],
                    onToggle = { on -> PanelRepository.updatePrefs { it.copy(sfxOverrides = it.sfxOverrides + (e.id to on)) } },
                    onPick = {
                        picking = e
                        picker.launch(arrayOf("audio/*"))
                    },
                    onClear = { SoundBoard.clearCustom(e) },
                )
            }
        }
        item {
            Row(Modifier.fillMaxWidth().padding(16.dp)) {
                TextButton(onClick = {
                    PanelRepository.updatePrefs { it.copy(sfxOverrides = emptyMap()) }
                }) { Text("開關恢復預設") }
            }
            Spacer(Modifier.height(16.dp))
        }
    }
}

@Composable
private fun SoundRow(
    e: SfxEvent,
    enabled: Boolean,
    master: Boolean,
    custom: String?,
    onToggle: (Boolean) -> Unit,
    onPick: () -> Unit,
    onClear: () -> Unit,
) {
    var menu by remember { mutableStateOf(false) }
    ListItem(
        headlineContent = { Text(e.label) },
        supportingContent = {
            Text(
                if (custom != null) "自選音檔 · ${e.desc}" else e.desc,
                color = if (custom != null) Flag.Yellow else MaterialTheme.colorScheme.onSurfaceVariant,
            )
        },
        trailingContent = {
            Row(verticalAlignment = Alignment.CenterVertically) {
                IconButton(onClick = { SoundBoard.preview(e) }) {
                    Icon(Icons.Outlined.PlayArrow, contentDescription = "試聽${e.label}")
                }
                Switch(checked = enabled, onCheckedChange = onToggle, enabled = master)
                Box {
                    IconButton(onClick = { menu = true }) {
                        Icon(Icons.Outlined.MoreVert, contentDescription = "${e.label}更多選項")
                    }
                    DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                        DropdownMenuItem(text = { Text("選擇自己的音檔") }, onClick = { menu = false; onPick() })
                        if (custom != null) {
                            DropdownMenuItem(text = { Text("還原內建音效") }, onClick = { menu = false; onClear() })
                        }
                    }
                }
            }
        },
        colors = ListItemDefaults.colors(containerColor = MaterialTheme.colorScheme.background),
        modifier = Modifier.clickable(enabled = master) { onToggle(!enabled) },
    )
}
