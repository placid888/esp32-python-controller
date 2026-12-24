package com.esp32hud.panel

import android.content.ContentResolver
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.graphics.ColorMatrix
import android.graphics.ColorMatrixColorFilter
import android.graphics.ImageDecoder
import android.graphics.Paint
import android.net.Uri
import android.os.Build
import android.text.Layout
import android.text.StaticLayout
import android.text.TextPaint
import java.io.ByteArrayOutputStream
import kotlin.math.min
import kotlin.math.roundToInt

enum class GuideFit(val label: String) { AUTO("自動"), FILL("填滿寬度"), WHOLE("整張縮小") }

enum class GuideTextSize(val label: String, val px: Float) { SMALL("小", 30f), MEDIUM("中", 38f), LARGE("大", 50f) }

/** 把圖片或文字畫成 S31 攻略頁（1024×600） */
object GuideRender {
    private const val BG = 0xFF0B0E13.toInt()
    private const val FG = 0xFFE8ECF2.toInt()
    private const val PAD_X = 48
    private const val PAD_Y = 32

    /** 一頁一頁交出畫面與（第幾頁, 共幾頁）；收下的人負責 recycle */
    fun image(cr: ContentResolver, uri: Uri, fit: GuideFit, onPage: (Bitmap, Int, Int) -> Unit) {
        val src = decode(cr, uri, fit)
        try {
            val tops = GuideLayout.slices(src.height)
            tops.forEachIndexed { i, top -> onPage(slice(src, top), i, tops.size) }
        } finally {
            src.recycle()
        }
    }

    fun text(text: String, size: GuideTextSize, onPage: (Bitmap, Int, Int) -> Unit) {
        val paint = TextPaint(Paint.ANTI_ALIAS_FLAG).apply {
            color = FG
            textSize = size.px
        }
        val l = StaticLayout.Builder.obtain(text, 0, text.length, paint, GuideLayout.W - 2 * PAD_X)
            .setAlignment(Layout.Alignment.ALIGN_NORMAL)
            .setLineSpacing(0f, 1.15f)
            .build()
        val pages = GuideLayout.textPages((0 until l.lineCount).map { l.getLineBottom(it) }, GuideLayout.H - 2 * PAD_Y)
        pages.forEachIndexed { i, lines -> onPage(textPage(l, lines), i, pages.size) }
    }

    private fun blank(): Bitmap =
        Bitmap.createBitmap(GuideLayout.W, GuideLayout.H, Bitmap.Config.ARGB_8888).apply { eraseColor(BG) }

    private fun slice(src: Bitmap, top: Int): Bitmap = blank().also {
        val x = (GuideLayout.W - src.width) / 2f
        val y = if (src.height < GuideLayout.H) (GuideLayout.H - src.height) / 2f else -top.toFloat()
        Canvas(it).drawBitmap(src, x, y, null)
    }

    private fun textPage(l: StaticLayout, lines: IntRange): Bitmap = blank().also {
        val top = l.getLineTop(lines.first)
        Canvas(it).run {
            translate(PAD_X.toFloat(), PAD_Y.toFloat())
            clipRect(0, 0, l.width, l.getLineBottom(lines.last) - top)
            translate(0f, -top.toFloat())
            l.draw(this)
        }
    }

    private fun target(w: Int, h: Int, fit: GuideFit): Pair<Int, Int> {
        if (fit == GuideFit.FILL || (fit == GuideFit.AUTO && GuideLayout.shouldFill(w, h))) {
            val th = (h.toLong() * GuideLayout.W / w).toInt().coerceAtLeast(1)
            if (GuideLayout.slices(th).size > GuideLayout.MAX_PAGES) {
                throw GuideException("這張圖太長，填滿寬度會超過 ${GuideLayout.MAX_PAGES} 頁，請先裁短")
            }
            return GuideLayout.W to th
        }
        // 很小的圖最多放大兩倍，再大只會糊
        val k = min(2.0, min(GuideLayout.W / w.toDouble(), GuideLayout.H / h.toDouble()))
        return (w * k).roundToInt().coerceAtLeast(1) to (h * k).roundToInt().coerceAtLeast(1)
    }

    /** 直接解碼成要用的大小，長截圖才不會把記憶體用光 */
    private fun decode(cr: ContentResolver, uri: Uri, fit: GuideFit): Bitmap {
        try {
            if (Build.VERSION.SDK_INT >= 28) {
                return ImageDecoder.decodeBitmap(ImageDecoder.createSource(cr, uri)) { d, info, _ ->
                    val (w, h) = target(info.size.width, info.size.height, fit)
                    d.setTargetSize(w, h)
                    d.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
                }
            }
            val o = BitmapFactory.Options().apply { inJustDecodeBounds = true }
            cr.openInputStream(uri).use { BitmapFactory.decodeStream(it, null, o) }
            if (o.outWidth <= 0) throw GuideException("這張圖打不開")
            val (w, h) = target(o.outWidth, o.outHeight, fit)
            var n = 1
            while (o.outWidth / (n * 2) >= w) n *= 2
            val raw = cr.openInputStream(uri).use {
                BitmapFactory.decodeStream(it, null, BitmapFactory.Options().apply { inSampleSize = n })
            } ?: throw GuideException("這張圖打不開")
            return Bitmap.createScaledBitmap(raw, w, h, true).also { if (it !== raw) raw.recycle() }
        } catch (e: GuideException) {
            throw e
        } catch (_: Exception) {
            throw GuideException("這張圖打不開，可能已被刪除或格式不支援")
        }
    }

    /** 轉成板子要的 JPEG（1024×608、亮度壓進 16~235），太大就降品質 */
    fun encode(page: Bitmap, maxBytes: Int = 250_000): ByteArray {
        val out = Bitmap.createBitmap(GuideLayout.W, GuideLayout.JPEG_H, Bitmap.Config.ARGB_8888)
        val low = GuideLayout.studioLevel(0)
        out.eraseColor(0xFF000000.toInt() or (low shl 16) or (low shl 8) or low)
        val k = 219f / 255f
        val matrix = floatArrayOf(
            k, 0f, 0f, 0f, 16f,
            0f, k, 0f, 0f, 16f,
            0f, 0f, k, 0f, 16f,
            0f, 0f, 0f, 1f, 0f,
        )
        Canvas(out).drawBitmap(page, 0f, 0f, Paint().apply { colorFilter = ColorMatrixColorFilter(ColorMatrix(matrix)) })
        try {
            for (q in intArrayOf(92, 85, 78, 70, 60, 45, 30)) {
                val o = ByteArrayOutputStream(128 * 1024)
                out.compress(Bitmap.CompressFormat.JPEG, q, o)
                if (o.size() <= maxBytes) return o.toByteArray()
            }
        } finally {
            out.recycle()
        }
        throw GuideException("這一頁太複雜，壓不到板子收得下的大小")
    }
}
