package dev.margin.app

import android.content.Context
import android.content.SharedPreferences
import android.os.Handler
import android.os.Looper
import android.util.Log
import android.view.KeyEvent
import android.view.inputmethod.InputMethodManager
import android.widget.Toast
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.content.edit
import java.net.HttpURLConnection
import java.net.URL
import kotlin.concurrent.thread
import kotlin.reflect.KProperty

enum class Panel { Notes, Actions, Format, Settings }

/** A setting kept in the preferences and observed by the UI. */
class Setting<T>(private val prefs: SharedPreferences, private val name: String, default: T) {
    @Suppress("UNCHECKED_CAST")
    private var value by mutableStateOf(prefs.all[name] as? T ?: default)

    operator fun getValue(owner: Any?, property: KProperty<*>): T = value
    operator fun setValue(owner: Any?, property: KProperty<*>, new: T) {
        value = new
        prefs.edit {
            when (new) {
                is String -> putString(name, new)
                is Boolean -> putBoolean(name, new)
                is Float -> putFloat(name, new)
                else -> error("unsupported setting $name")
            }
        }
    }
}

/** The app's state: the open note, the panel over it, and the settings. */
class MarginState(private val context: Context, systemDark: Boolean) {
    private val prefs = context.getSharedPreferences("settings", Context.MODE_PRIVATE)

    /** "system", "light" or "dark". */
    var appearance by Setting(prefs, "appearance", "system")
    var lightTheme by Setting(prefs, "light_theme", "Daylight")
    var darkTheme by Setting(prefs, "dark_theme", "Margin")
    var glass by Setting(prefs, "glass", true)
    var formatBar by Setting(prefs, "format_bar", true)
    private var size by Setting(prefs, "text_size", DEFAULT_SIZE)
    private var lastNote by Setting(prefs, "last_note", "")

    var systemDark by mutableStateOf(systemDark)
    var blurAvailable by mutableStateOf(false)
    var keyboard by mutableStateOf(false)
    var panel by mutableStateOf<Panel?>(null)
    var title by mutableStateOf("")
        private set
    var words by mutableIntStateOf(0)
        private set
    var formats by mutableStateOf<Formats>(emptySet())
        private set
    var canUndo by mutableStateOf(false)
        private set
    var canRedo by mutableStateOf(false)
        private set
    var notes by mutableStateOf(emptyList<Note>())
        private set
    var noteId by mutableStateOf("")
        private set

    val themes = Core.themes()
    val dark get() = when (appearance) { "light" -> false; "dark" -> true; else -> systemDark }
    val palette: Palette
        get() {
            val name = if (dark) darkTheme else lightTheme
            return themes.firstOrNull { it.name == name } ?: themes.first()
        }

    val editor: NoteEditor
    val pager: NotePager

    private val handler = Handler(Looper.getMainLooper())
    private val saveLater = Runnable { save() }
    private var dirty = false
    private val memories = HashMap<String, Pair<NoteEditor.Memory, Int>>()

    init {
        Core.call("open", "dir" to context.filesDir.path)
        editor = NoteEditor(context, palette).also {
            it.bodySize = size
            it.onEdited = ::edited
            it.onState = ::readEditor
            it.onShortcut = ::shortcut
        }
        pager = NotePager(context, editor).also {
            it.onStep = ::step
            it.titleAt = { by -> notes.getOrNull(index + by)?.title }
            it.onZoom = { factor -> zoom(size * factor) }
        }
        notes = Core.notes()
        if (notes.isEmpty()) {
            Core.call("create", "text" to WELCOME)
            notes = Core.notes()
        }
        show(notes.firstOrNull { it.id == lastNote }?.id ?: notes.first().id)
        refreshRates()
    }

    // ---- The open note ---------------------------------------------------------------

    val index get() = notes.indexOfFirst { it.id == noteId }
    val current get() = notes.getOrNull(index)

    private fun edited() {
        dirty = true
        handler.removeCallbacks(saveLater)
        handler.postDelayed(saveLater, AUTOSAVE_MS)
    }

    private fun readEditor() {
        words = editor.doc.words
        formats = editor.formats()
        canUndo = editor.canUndo
        canRedo = editor.canRedo
    }

    /** Writes the open note now, if it changed. */
    fun save() {
        handler.removeCallbacks(saveLater)
        if (!dirty) return
        try {
            Core.call("save", "id" to noteId, "text" to editor.text.toString())
            dirty = false
        } catch (error: IllegalStateException) {
            // The text stays in the editor and is saved again on the next edit or pause.
            Log.e("Margin", "cannot save the note", error)
            Toast.makeText(context, "Cannot save this note: ${error.message}", Toast.LENGTH_LONG).show()
        }
        refresh()
    }

    fun refresh() {
        notes = Core.notes()
        title = current?.title.orEmpty()
    }

    private fun show(id: String) {
        val memory = memories[id]
        val text = Core.call("load", "id" to id) as String
        noteId = id
        lastNote = id
        title = current?.title.orEmpty()
        editor.load(text, memory?.first)
        pager.scroll.post { pager.scroll.scrollTo(0, memory?.second ?: 0) }
    }

    fun open(id: String) {
        if (id == noteId) return
        leave()
        show(id)
    }

    private fun leave() {
        save()
        memories[noteId] = Pair(editor.remember(), pager.scroll.scrollY)
    }

    /** Creates a note after the open one, or reuses that one while it is empty. */
    fun create(text: String = "") {
        panel = null
        if (editor.text.isNotBlank()) {
            leave()
            val id = Core.call("create", "id" to noteId, "text" to text) as String
            notes = Core.notes()
            show(id)
        } else if (text.isNotEmpty()) {
            Core.call("save", "id" to noteId, "text" to text)
            dirty = false
            refresh()
            show(noteId)
        }
        write()
    }

    /** Puts the caret in the note and shows the keyboard. */
    fun write() {
        editor.requestFocus()
        editor.whenWindowFocused { context.getSystemService(InputMethodManager::class.java).showSoftInput(editor, 0) }
    }

    fun hideKeyboard() {
        context.getSystemService(InputMethodManager::class.java).hideSoftInputFromWindow(pager.windowToken, 0)
        pager.requestFocus()
    }

    fun duplicate() {
        leave()
        val id = Core.call("duplicate", "id" to noteId) as String
        notes = Core.notes()
        show(id)
    }

    fun pin(note: Note) {
        save()
        Core.call("pin", "id" to note.id, "pinned" to !note.pinned)
        refresh()
    }

    /** Moves the note to the notes folder's `.trash`. */
    fun delete(id: String) {
        val at = notes.indexOfFirst { it.id == id }
        if (id == noteId) save()
        Core.call("delete", "id" to id)
        memories -= id
        notes = Core.notes()
        if (notes.isEmpty()) {
            Core.call("create", "text" to "")
            notes = Core.notes()
        }
        if (id == noteId) show(notes[at.coerceIn(0, notes.size - 1)].id)
    }

    private fun step(by: Int): Boolean {
        val next = notes.getOrNull(index + by) ?: return false
        open(next.id)
        return true
    }

    // ---- Look --------------------------------------------------------------------------

    fun applyPalette() {
        editor.palette = palette
    }

    val textSize get() = size

    fun zoom(to: Float) {
        size = to.coerceIn(11f, 32f)
        editor.bodySize = size
    }

    // ---- Hardware keyboards ------------------------------------------------------------

    fun shortcut(event: KeyEvent): Boolean {
        when (event.keyCode) {
            KeyEvent.KEYCODE_N -> create()
            KeyEvent.KEYCODE_K -> panel = Panel.Actions
            KeyEvent.KEYCODE_P -> if (event.isShiftPressed) current?.let(::pin) else panel = Panel.Notes
            KeyEvent.KEYCODE_D -> duplicate()
            KeyEvent.KEYCODE_LEFT_BRACKET -> pager.slide(-1)
            KeyEvent.KEYCODE_RIGHT_BRACKET -> pager.slide(1)
            KeyEvent.KEYCODE_COMMA -> panel = Panel.Settings
            KeyEvent.KEYCODE_EQUALS -> zoom(size + 1)
            KeyEvent.KEYCODE_MINUS -> zoom(size - 1)
            KeyEvent.KEYCODE_0 -> zoom(DEFAULT_SIZE)
            KeyEvent.KEYCODE_F -> if (event.isShiftPressed) formatBar = !formatBar else return false
            else -> return false
        }
        return true
    }

    // ---- Currency rates ------------------------------------------------------------------

    private fun refreshRates() {
        if (Core.call("rates_stale") != true) return
        thread(name = "rates") {
            // Offline, the cached rates (or the ones in the app) stay in use.
            val json = runCatching {
                val connection = URL(RATES_URL).openConnection() as HttpURLConnection
                connection.connectTimeout = 5000
                connection.readTimeout = 5000
                try {
                    connection.inputStream.use { it.readBytes().decodeToString() }
                } finally {
                    connection.disconnect()
                }
            }.getOrNull() ?: return@thread
            handler.post {
                runCatching { Core.call("rates", "json" to json) }
                    .onSuccess { editor.recalculate() }
                    .onFailure { Log.w("Margin", "ignored the currency rates", it) }
            }
        }
    }

    companion object {
        const val DEFAULT_SIZE = 16f
        private const val AUTOSAVE_MS = 400L
        private const val RATES_URL = "https://api.frankfurter.dev/v1/latest?base=EUR"

        private const val WELCOME = """# Welcome to Margin

A scratchpad for your pocket. Markdown styles as you type; math answers in the margin.

## Try it
- [x] Open Margin
- [ ] Tap a box to check it, hold it to move the item
- [ ] Swipe with two fingers to flip notes, pinch to zoom
- [ ] Tap a result to copy it

## Math
price = 1200
price * 12
20% of 150
sum

## Units and money
5 km in miles
100 USD in EUR
"""
    }
}
