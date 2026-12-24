package com.esp32hud.panel

import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.viewModels
import com.esp32hud.panel.ui.GuideScreen
import com.esp32hud.panel.ui.PanelTheme

/** 傳攻略到 S31：從別的 App 分享進來，或從「工具 → 遠端」打開 */
class GuideActivity : ComponentActivity() {
    private val vm: GuideViewModel by viewModels()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        PanelRepository.init(this)
        // 畫面固定深色，狀態列圖示也要固定用淺色
        val bar = SystemBarStyle.dark(android.graphics.Color.TRANSPARENT)
        enableEdgeToEdge(bar, bar)
        if (!vm.taken) {
            vm.taken = true
            take(intent)
        }
        setContent { PanelTheme { GuideScreen(vm, onBack = { finish() }) } }
    }

    private fun take(i: Intent) {
        if (i.action != Intent.ACTION_SEND && i.action != Intent.ACTION_SEND_MULTIPLE) return
        // 只收別的 App 授權的內容，不碰 file:// 路徑
        val uris = streams(i).filter { it.scheme == "content" }
        val text = i.getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString().orEmpty()
        when {
            uris.isNotEmpty() && i.type?.startsWith("text/") != true -> vm.setImages(uris)
            text.isNotBlank() -> vm.setText(text)
        }
    }

    @Suppress("DEPRECATION")
    private fun streams(i: Intent): List<Uri> = when {
        i.action == Intent.ACTION_SEND_MULTIPLE ->
            if (Build.VERSION.SDK_INT >= 34) i.getParcelableArrayListExtra(Intent.EXTRA_STREAM, Uri::class.java).orEmpty()
            else i.getParcelableArrayListExtra<Uri>(Intent.EXTRA_STREAM).orEmpty()
        Build.VERSION.SDK_INT >= 34 -> listOfNotNull(i.getParcelableExtra(Intent.EXTRA_STREAM, Uri::class.java))
        else -> listOfNotNull(i.getParcelableExtra<Uri>(Intent.EXTRA_STREAM))
    }
}
