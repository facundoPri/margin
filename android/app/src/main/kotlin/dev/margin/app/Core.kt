package dev.margin.app

import org.json.JSONArray
import org.json.JSONObject
import org.json.JSONTokener

/** The Rust core (`crates/margin-android`): one call, JSON in and out. */
object Core {
    init {
        System.loadLibrary("margin_core")
    }

    @JvmStatic
    private external fun nativeCall(op: ByteArray, args: ByteArray): ByteArray

    /** Runs `op`; throws [IllegalStateException] with the core's message when it fails. */
    fun call(op: String, vararg args: Pair<String, Any?>): Any? {
        val json = JSONObject()
        for ((key, value) in args) json.put(key, value ?: JSONObject.NULL)
        val out = nativeCall(op.encodeToByteArray(), json.toString().encodeToByteArray())
        return JSONTokener(out.decodeToString()).nextValue().takeIf { it != JSONObject.NULL }
    }

    fun analyze(text: String) = Doc(text.length, call("analyze", "text" to text) as JSONObject)

    fun command(text: String, anchor: Int, head: Int, command: String, arg: Any? = null) = EditState(
        call(
            "command", "text" to text, "anchor" to anchor, "head" to head,
            "command" to command, "arg" to arg,
        ) as JSONObject,
    )

    fun notes(query: String = ""): List<Note> =
        (call("list", "query" to query) as JSONArray).objects().map(::Note)

    fun themes(): List<Palette> = (call("themes") as JSONArray).objects().map(::Palette)
}

/** A text and its selection, as an editing command leaves them. */
class EditState(val text: String, val anchor: Int, val head: Int) {
    constructor(json: JSONObject) : this(json.getString("text"), json.getInt("anchor"), json.getInt("head"))
}

class Note(json: JSONObject) {
    val id: String = json.getString("id")
    val title: String = json.getString("title")
    val pinned = json.getBoolean("pinned")
    val modified = json.getLong("modified")
    val characters = json.getInt("characters")
    val snippet: String? = json.optString("snippet").takeIf { !json.isNull("snippet") && it.isNotEmpty() }
}

/** `[start, end)` in the note's text. */
class Span(array: JSONArray) {
    val start = array.getInt(0)
    val end = array.getInt(1)
}

class Inline(json: JSONObject) {
    /** b, i, bi, s, c or l (see `style_code` in analyze.rs). */
    val style: String = json.getString("s")
    val range = Span(json.getJSONArray("r"))
    val markers = json.getJSONArray("m").arrays().map(::Span)
}

class Line(json: JSONObject) {
    val kind: String = json.getString("k")
    /** Heading level, the number of an ordered item, or 1 for a done task. */
    val value = json.getLong("n")
    val level = json.getInt("l")
    val start: Int
    val end: Int
    val marker = Span(json.getJSONArray("m"))
    val content = Span(json.getJSONArray("c"))
    val spans = json.getJSONArray("s").objects().map(::Inline)
    val result: String? = json.text("d")
    val copy: String? = json.text("y")
    val dim = json.optJSONArray("q")?.arrays()?.map(::Span).orEmpty()
    val image: String? = json.text("i")
    val imageWidth = json.optInt("w", 0)
    val language: String? = json.text("g")

    init {
        val range = Span(json.getJSONArray("r"))
        start = range.start
        end = range.end
    }

    val isList get() = kind == "bullet" || kind == "ordered" || kind == "task"
    val isCode get() = kind == "code" || kind == "fence"
}

/** A fenced block: its fence lines; `close` is null while it is not closed. */
class CodeBlock(array: JSONArray) {
    val open = array.getInt(0)
    val close = if (array.isNull(1)) null else array.getInt(1)
    fun last(lines: Int) = close ?: (lines - 1)
}

/** What the core reads in a text of `length` characters. */
class Doc(val length: Int, json: JSONObject) {
    val lines = json.getJSONArray("lines").objects().map(::Line)
    val code = json.getJSONArray("code").arrays().map(::CodeBlock)
    val words = json.getInt("words")

    fun lineAt(offset: Int): Int {
        val found = lines.binarySearchBy(offset) { it.start }
        return (if (found >= 0) found else -found - 2).coerceIn(0, lines.size - 1)
    }

    fun codeAt(line: Int) = code.firstOrNull { line in it.open..it.last(lines.size) }
}

/** A theme's colors, derived by the desktop app's `tone.rs`. */
class Palette(json: JSONObject) {
    val name: String = json.getString("name")
    val dark = json.getBoolean("dark")
    val glass = json.getBoolean("glass")
    val surface = json.color("surface")
    val text = json.color("text")
    val textDim = json.color("textDim")
    val textDisabled = json.color("textDisabled")
    val marker = json.color("marker")
    val accent = json.color("accent")
    val accentWash = json.color("accentWash")
    val selection = json.color("selection")
    val result = json.color("result")
    val checkbox = json.color("checkbox")
    val checkboxStroke = json.color("checkboxStroke")
    val checkMark = json.color("checkMark")
    val bullet = json.color("bullet")
    val codeBg = json.color("codeBg")
    val codeText = json.color("codeText")
    val codeBorder = json.color("codeBorder")
    val inlineCodeBg = json.color("inlineCodeBg")
    val border = json.color("border")
    val hairline = json.color("hairline")
    val pressed = json.color("pressed")
    val popover = json.color("popover")
    val popoverBorder = json.color("popoverBorder")
    val placeholder = json.color("placeholder")
    val title = json.color("title")
    val icon = json.color("icon")
}

private fun JSONObject.color(key: String) = getLong(key).toInt()
private fun JSONObject.text(key: String) = if (has(key) && !isNull(key)) getString(key) else null
private fun JSONArray.objects() = List(length()) { getJSONObject(it) }
private fun JSONArray.arrays() = List(length()) { getJSONArray(it) }
