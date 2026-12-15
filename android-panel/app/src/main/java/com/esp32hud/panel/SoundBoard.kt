package com.esp32hud.panel

import android.content.Context
import android.media.AudioAttributes
import android.media.SoundPool
import android.net.Uri
import android.provider.OpenableColumns
import android.webkit.MimeTypeMap
import java.io.File
import java.util.concurrent.ConcurrentHashMap

/**
 * 音效播放：內建音效開機時合成成 WAV 放快取；使用者自選的音檔複製到 App 私有目錄（只存在這支手機）。
 */
object SoundBoard {
    /** 自選音檔上限：SoundPool 會整段解碼進記憶體，太長的檔案不適合 */
    const val MAX_CUSTOM_BYTES = 3L * 1024 * 1024
    private const val MIN_GAP_MS = 350L
    /** 改了合成配方就加一，讓快取重新產生 */
    private const val SYNTH_VERSION = 1

    private var pool: SoundPool? = null
    private lateinit var builtinDir: File
    private lateinit var customDir: File
    private val ids = ConcurrentHashMap<SfxEvent, Int>()
    private val lastPlay = ConcurrentHashMap<SfxEvent, Long>()

    @Synchronized
    fun init(context: Context) {
        if (pool != null) return
        val app = context.applicationContext
        builtinDir = File(app.cacheDir, "sfx").apply { mkdirs() }
        customDir = File(app.filesDir, "sfx_custom").apply { mkdirs() }
        pool = SoundPool.Builder()
            .setMaxStreams(6)
            .setAudioAttributes(
                AudioAttributes.Builder()
                    .setUsage(AudioAttributes.USAGE_GAME)
                    .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
                    .build()
            )
            .build()
        Thread({ SfxEvent.entries.forEach(::load) }, "sfx-load").start()
    }

    /** 依偏好決定要不要播（事件關閉、總開關關閉、太密集都不播） */
    fun play(e: SfxEvent) {
        val p = PanelRepository.prefs.value
        if (!p.sfx || !p.sfxEnabled(e)) return
        val now = System.currentTimeMillis()
        val last = lastPlay[e] ?: 0L
        if (now - last < MIN_GAP_MS) return
        lastPlay[e] = now
        playNow(e, p.sfxVolume)
    }

    /** 試聽：不管開關 */
    fun preview(e: SfxEvent) = playNow(e, PanelRepository.prefs.value.sfxVolume)

    private fun playNow(e: SfxEvent, volume: Int) {
        val id = ids[e] ?: return
        val v = (volume.coerceIn(0, 100) / 100f)
        pool?.play(id, v, v, if (e.group == "警報" || e.gameKind in SfxEvent.URGENT_GAME) 2 else 1, 0, 1f)
    }

    /** 自選音檔：複製進 App 私有目錄並改用它；回傳錯誤訊息或 null */
    fun setCustom(context: Context, e: SfxEvent, uri: Uri): String? {
        val cr = context.contentResolver
        val size = cr.query(uri, arrayOf(OpenableColumns.SIZE), null, null, null)?.use { c ->
            if (c.moveToFirst() && !c.isNull(0)) c.getLong(0) else -1L
        } ?: -1L
        if (size > MAX_CUSTOM_BYTES) return "檔案太大（上限 3 MB），請剪成幾秒的短音效。"
        val ext = MimeTypeMap.getSingleton().getExtensionFromMimeType(cr.getType(uri) ?: "")
            ?.takeIf { it.isNotBlank() } ?: "audio"
        val dest = File(customDir, "${e.id}.$ext")
        try {
            customDir.listFiles { f -> f.nameWithoutExtension == e.id }?.forEach { it.delete() }
            var copied = 0L
            cr.openInputStream(uri)?.use { input ->
                dest.outputStream().use { out ->
                    val buf = ByteArray(64 * 1024)
                    while (true) {
                        val n = input.read(buf)
                        if (n < 0) break
                        copied += n
                        if (copied > MAX_CUSTOM_BYTES) throw IllegalStateException("too big")
                        out.write(buf, 0, n)
                    }
                }
            } ?: return "讀不到這個檔案。"
        } catch (_: IllegalStateException) {
            dest.delete()
            return "檔案太大（上限 3 MB），請剪成幾秒的短音效。"
        } catch (_: Exception) {
            dest.delete()
            return "複製檔案失敗。"
        }
        PanelRepository.updatePrefs { it.copy(sfxCustom = it.sfxCustom + (e.id to dest.name)) }
        reload(e)
        return null
    }

    fun clearCustom(e: SfxEvent) {
        customDir.listFiles { f -> f.nameWithoutExtension == e.id }?.forEach { it.delete() }
        PanelRepository.updatePrefs { it.copy(sfxCustom = it.sfxCustom - e.id) }
        reload(e)
    }

    private fun reload(e: SfxEvent) {
        Thread({ load(e) }, "sfx-reload").start()
    }

    @Synchronized
    private fun load(e: SfxEvent) {
        val p = pool ?: return
        ids.remove(e)?.let { p.unload(it) }
        val custom = PanelRepository.prefs.value.sfxCustom[e.id]?.let { File(customDir, it) }?.takeIf { it.isFile }
        val file = custom ?: File(builtinDir, "${e.id}_v$SYNTH_VERSION.wav").also {
            if (!it.isFile) it.writeBytes(SfxSynth.wav(SfxSynth.render(SfxSynth.recipe(e))))
        }
        ids[e] = p.load(file.absolutePath, 1)
    }
}
