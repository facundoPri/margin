package dev.margin.app

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapShader
import android.graphics.Canvas
import android.graphics.ImageDecoder
import android.graphics.Matrix
import android.graphics.Paint
import android.graphics.RectF
import android.graphics.Shader
import android.net.Uri
import java.io.File
import java.util.concurrent.Executors
import kotlin.math.roundToInt

/** The images of the open notes, decoded in the background and kept by path. */
class Images(private val editor: NoteEditor) {
    private val bitmaps = object : LinkedHashMap<String, Bitmap>(8, 0.75f, true) {
        override fun removeEldestEntry(eldest: MutableMap.MutableEntry<String, Bitmap>) = size > 12
    }
    /** Pixel sizes of the images seen, null for one that cannot be read; outlive their bitmaps. */
    private val sizes = HashMap<String, Pair<Int, Int>?>()
    private val loading = HashSet<String>()

    private fun load(path: String) {
        if (!loading.add(path)) return
        val file = Core.call("asset", "path" to path) as String?
        worker.execute {
            val bitmap = file?.let { runCatching { decode(ImageDecoder.createSource(File(it)), 1600) }.getOrNull() }
            editor.post {
                loading -= path
                val known = path in sizes
                sizes[path] = bitmap?.let { Pair(it.width, it.height) }
                if (bitmap != null) {
                    bitmaps[path] = bitmap
                    if (known) editor.invalidate() else editor.imagesChanged()
                }
            }
        }
    }

    /** Width and height to draw `path` at; null until it loads or when it cannot. */
    fun size(path: String, wanted: Float, maxWidth: Int, maxHeight: Float): Pair<Int, Int>? {
        if (path !in sizes) load(path)
        val (width, height) = sizes[path] ?: return null
        if (maxWidth <= 0) return null
        var scale = minOf(if (wanted > 0) wanted else width.toFloat(), maxWidth.toFloat()) / width
        if (wanted <= 0) scale = minOf(scale, maxHeight / height)
        return Pair((width * scale).roundToInt().coerceAtLeast(1), (height * scale).roundToInt().coerceAtLeast(1))
    }

    private val paint = Paint(Paint.ANTI_ALIAS_FLAG or Paint.FILTER_BITMAP_FLAG)

    fun draw(canvas: Canvas, path: String, bounds: RectF, radius: Float) {
        val bitmap = bitmaps[path] ?: return load(path)
        val fit = Matrix().apply {
            setRectToRect(RectF(0f, 0f, bitmap.width.toFloat(), bitmap.height.toFloat()), bounds, Matrix.ScaleToFit.FILL)
        }
        paint.shader = BitmapShader(bitmap, Shader.TileMode.CLAMP, Shader.TileMode.CLAMP).apply { setLocalMatrix(fit) }
        canvas.drawRoundRect(bounds, radius, radius, paint)
    }

    companion object {
        private val worker = Executors.newSingleThreadExecutor()

        /** Decodes upright (EXIF applied), its longer side at most `limit` pixels. */
        private fun decode(source: ImageDecoder.Source, limit: Int): Bitmap =
            ImageDecoder.decodeBitmap(source) { decoder, info, _ ->
                decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
                val scale = limit.toFloat() / maxOf(info.size.width, info.size.height)
                if (scale < 1) {
                    decoder.setTargetSize(
                        (info.size.width * scale).roundToInt().coerceAtLeast(1),
                        (info.size.height * scale).roundToInt().coerceAtLeast(1),
                    )
                }
            }

        /**
         * Saves a picked image beside note `id` as a PNG or JPEG (the phone's
         * HEIC photos would not open everywhere) and passes its path in the
         * note to `done`, on the main thread; null when it cannot be read.
         */
        fun import(context: Context, id: String, uri: Uri, done: (String?) -> Unit) {
            val app = context.applicationContext
            worker.execute {
                val path = runCatching {
                    val bitmap = decode(ImageDecoder.createSource(app.contentResolver, uri), 2400)
                    val png = bitmap.hasAlpha()
                    val file = File.createTempFile("import", null, app.cacheDir)
                    try {
                        file.outputStream().use {
                            bitmap.compress(if (png) Bitmap.CompressFormat.PNG else Bitmap.CompressFormat.JPEG, 90, it)
                        }
                        Core.call("image", "id" to id, "path" to file.path, "ext" to if (png) "png" else "jpg") as String
                    } finally {
                        file.delete()
                    }
                }.getOrNull()
                app.mainExecutor.execute { done(path) }
            }
        }
    }
}
