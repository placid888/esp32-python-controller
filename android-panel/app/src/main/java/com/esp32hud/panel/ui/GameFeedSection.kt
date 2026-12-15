package com.esp32hud.panel.ui

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.VolumeDown
import androidx.compose.material.icons.automirrored.outlined.VolumeUp
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Slider
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.esp32hud.panel.GameAudioPlayer
import com.esp32hud.panel.PanelRepository
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import kotlin.math.roundToInt

/** 音效頁最上方：收聽遊戲聲音（串流）與遊戲警示（插件偵測） */
@Composable
fun GameFeedSection() {
    val prefs by PanelRepository.prefs.collectAsStateWithLifecycle()
    val state by PanelRepository.state.collectAsStateWithLifecycle()
    val player by GameAudioPlayer.status.collectAsStateWithLifecycle()
    var vol by remember(prefs.gameAudioVolume) { mutableFloatStateOf(prefs.gameAudioVolume.toFloat()) }
    val c = state.control

    Column {
        SectionTitle("收聽遊戲聲音", Modifier.padding(horizontal = 16.dp))
        PrefSwitch(
            "把遊戲的聲音傳到手機",
            "主控台錄下魔獸的聲音（找不到魔獸時錄電腦全部聲音）經 Wi-Fi 傳來，延遲約 0.1～0.2 秒",
            prefs.gameAudio,
        ) { on -> PanelRepository.updatePrefs { it.copy(gameAudio = on) } }
        if (prefs.gameAudio) {
            SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth().padding(horizontal = 16.dp)) {
                val opts = listOf(1 to "標準（省流量）", 2 to "高音質")
                opts.forEachIndexed { i, (q, label) ->
                    SegmentedButton(
                        selected = prefs.gameAudioQuality == q,
                        onClick = { PanelRepository.updatePrefs { it.copy(gameAudioQuality = q) } },
                        shape = SegmentedButtonDefaults.itemShape(i, opts.size),
                    ) { Text(label) }
                }
            }
            Row(Modifier.padding(horizontal = 16.dp), verticalAlignment = Alignment.CenterVertically) {
                Icon(Icons.AutoMirrored.Outlined.VolumeDown, contentDescription = null, tint = MaterialTheme.colorScheme.onSurfaceVariant)
                Slider(
                    value = vol,
                    onValueChange = { vol = it },
                    onValueChangeFinished = {
                        val v = vol.roundToInt()
                        PanelRepository.updatePrefs { it.copy(gameAudioVolume = v) }
                    },
                    valueRange = 0f..100f,
                    modifier = Modifier.weight(1f).padding(horizontal = 8.dp),
                )
                Icon(Icons.AutoMirrored.Outlined.VolumeUp, contentDescription = null, tint = MaterialTheme.colorScheme.onSurfaceVariant)
                Text("${vol.roundToInt()}", style = MaterialTheme.typography.labelLarge, modifier = Modifier.width(40.dp).padding(start = 8.dp))
            }
            val (text, color) = audioStatus(player, c.gsState, c.gsText, c.allowed, c.known)
            Text(
                text,
                color = color,
                style = MaterialTheme.typography.labelMedium,
                modifier = Modifier.padding(horizontal = 16.dp, vertical = 6.dp),
            )
        }

        SectionTitle("遊戲警示", Modifier.padding(horizontal = 16.dp))
        PrefSwitch(
            "遊戲警示轉到手機",
            "準備確認、團隊警告、首領點名、佇列找到隊伍、密語、死亡等（需要插件 4.5 與身分色塊）",
            prefs.gameAlerts,
        ) { on -> PanelRepository.updatePrefs { it.copy(gameAlerts = on) } }
        PrefSwitch(
            "唸出警示內容",
            "響完音效後用語音唸出種類與文字（要先開「語音提醒」）",
            prefs.gameAlertSpeak,
        ) { on -> PanelRepository.updatePrefs { it.copy(gameAlertSpeak = on) } }
        val recent = state.gameAlerts.take(5)
        if (recent.isEmpty()) {
            Text(
                "還沒收到遊戲警示。在遊戲輸入 /run ESP32AssistBlocks_TestAlert() 可以測試。",
                style = MaterialTheme.typography.labelMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(horizontal = 16.dp, vertical = 6.dp),
            )
        } else {
            val fmt = remember { SimpleDateFormat("HH:mm:ss", Locale.getDefault()) }
            recent.forEach { a ->
                Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 3.dp)) {
                    Text(
                        fmt.format(Date(a.atMs)),
                        style = MaterialTheme.typography.labelMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.width(72.dp),
                    )
                    Text(
                        if (a.text.isBlank()) a.label else "${a.label}｜${a.text}",
                        style = MaterialTheme.typography.bodyMedium,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
            }
        }
        Text(
            "每種警示的開關、試聽與自選音檔在下面「遊戲警示」分類。",
            style = MaterialTheme.typography.labelMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.padding(horizontal = 16.dp, vertical = 6.dp),
        )
    }
}

@Composable
private fun audioStatus(
    p: GameAudioPlayer.Status,
    gs: Int,
    gsText: String,
    allowed: Boolean,
    known: Boolean,
): Pair<String, Color> {
    val dim = MaterialTheme.colorScheme.onSurfaceVariant
    return when {
        p.error.isNotEmpty() -> p.error to Flag.Red
        known && !allowed -> "主控台沒有開「允許手機遙控」，無法要求串流" to Flag.Yellow
        gs == 3 -> "主控台：$gsText" to Flag.Red
        p.receiving -> {
            val q = if (p.channels == 2) "立體聲" else "單聲道"
            val src = if (gs == 2) "（電腦全部聲音）" else ""
            "正在收聽 ${p.rate / 1000} kHz $q$src" to Flag.Green
        }
        gs == 1 || gs == 2 -> "主控台正在串流，等待聲音…（遊戲沒聲音時不會傳）" to dim
        else -> "向主控台要求中…" to dim
    }
}
