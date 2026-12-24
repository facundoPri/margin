package dev.margin.app

import androidx.annotation.DrawableRes
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.delay
import kotlin.math.roundToInt

@Composable
private fun SearchField(query: String, hint: String, onChange: (String) -> Unit) {
    val palette = LocalPalette.current
    Row(Modifier.fillMaxWidth().height(50.dp).padding(horizontal = 18.dp), verticalAlignment = Alignment.CenterVertically) {
        Icon(R.drawable.search, Color(palette.accent))
        Spacer(Modifier.width(12.dp))
        BasicTextField(
            query, onChange, Modifier.weight(1f), singleLine = true,
            textStyle = TextStyle(color = Color(palette.text), fontSize = 16.sp),
            cursorBrush = SolidColor(Color(palette.accent)),
            decorationBox = { field ->
                Box(contentAlignment = Alignment.CenterStart) {
                    if (query.isEmpty()) Label(hint, 16.sp, Color(palette.placeholder))
                    field()
                }
            },
        )
        if (query.isNotEmpty()) IconButton(R.drawable.circle_x, "Clear", size = 36.dp) { onChange("") }
    }
    Hairline()
}

@Composable
private fun Hairline() = Box(Modifier.fillMaxWidth().height(1.dp).background(Color(LocalPalette.current.hairline)))

@Composable
private fun Header(text: String) = Label(
    text.uppercase(), 11.sp, Color(LocalPalette.current.textDim),
    Modifier.padding(start = 18.dp, top = 12.dp, bottom = 6.dp), weight = FontWeight.SemiBold,
)

// ---- Notes ---------------------------------------------------------------------------------

@Composable
fun NotesPanel(state: MarginState) {
    var query by remember { mutableStateOf("") }
    val notes = remember(query, state.notes) { if (query.isBlank()) state.notes else Core.notes(query) }
    Column {
        SearchField(query, "Search for notes…") { query = it }
        LazyColumn(Modifier.weight(1f, fill = false)) {
            if (query.isBlank()) {
                val (pinned, others) = notes.partition { it.pinned }
                if (pinned.isNotEmpty()) item { Header("Pinned") }
                items(pinned, { it.id }) { NoteRow(state, it) }
                if (others.isNotEmpty()) item { Header("Notes") }
                items(others, { it.id }) { NoteRow(state, it) }
            } else {
                if (notes.isEmpty()) item {
                    Label("No notes found", 14.sp, Color(LocalPalette.current.textDim), Modifier.padding(18.dp))
                }
                items(notes, { it.id }) { NoteRow(state, it) }
            }
            item { Spacer(Modifier.height(8.dp)) }
        }
    }
}

@Composable
private fun NoteRow(state: MarginState, note: Note) {
    val palette = LocalPalette.current
    val open = note.id == state.noteId
    var confirming by remember { mutableStateOf(false) }
    LaunchedEffect(confirming) {
        delay(3000)
        confirming = false
    }
    Row(
        Modifier.fillMaxWidth().padding(horizontal = 6.dp).clip(RoundedCornerShape(10.dp))
            .background(if (open) Color(palette.accentWash) else Color.Transparent)
            .clickable {
                state.open(note.id)
                state.panel = null
            }
            .semantics { selected = open }
            .height(58.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(Modifier.size(3.dp, 18.dp).background(if (open) Color(palette.accent) else Color.Transparent, CircleShape))
        Column(Modifier.weight(1f).padding(start = 9.dp)) {
            Label(note.title, 15.sp, Color(palette.text))
            Spacer(Modifier.height(3.dp))
            Row(verticalAlignment = Alignment.CenterVertically) {
                if (open) {
                    Box(Modifier.size(5.dp).background(Color(palette.accent), CircleShape))
                    Spacer(Modifier.width(6.dp))
                }
                val characters = if (note.characters == 1) "1 character" else "${note.characters} characters"
                val meta = note.snippet ?: "${if (open) "Current" else edited(note.modified)} • $characters"
                Label(meta, 12.5.sp, Color(palette.textDim))
            }
        }
        if (confirming) {
            Label(
                "Delete", 13.sp, Color(palette.accent),
                Modifier.clip(RoundedCornerShape(10.dp)).clickable(role = Role.Button) { state.delete(note.id) }
                    .padding(horizontal = 14.dp, vertical = 12.dp),
                weight = FontWeight.SemiBold,
            )
        } else {
            val dim = Color(if (open) palette.icon else palette.textDisabled)
            IconButton(
                if (note.pinned) R.drawable.pin_off else R.drawable.pin, if (note.pinned) "Unpin" else "Pin",
                size = 40.dp, color = dim,
            ) { state.pin(note) }
            IconButton(R.drawable.trash_2, "Delete", size = 40.dp, color = dim) { confirming = true }
        }
    }
}

/** "Edited 2 hours ago", in the desktop app's words. */
private fun edited(modified: Long): String {
    val minutes = (System.currentTimeMillis() - modified).coerceAtLeast(0) / 60_000
    val hours = minutes / 60
    val days = hours / 24
    val (n, unit) = when {
        minutes < 1 -> return "Edited just now"
        hours < 1 -> minutes to "minute"
        days < 1 -> hours to "hour"
        days < 2 -> return "Edited yesterday"
        days < 7 -> days to "day"
        days < 30 -> days / 7 to "week"
        days < 365 -> days / 30 to "month"
        else -> days / 365 to "year"
    }
    return "Edited $n $unit${if (n == 1L) "" else "s"} ago"
}

// ---- Actions -------------------------------------------------------------------------------

private class Action(
    @param:DrawableRes val icon: Int,
    val label: String,
    /** Rows of one group sit together. */
    val group: String,
    val enabled: Boolean = true,
    /** Stays open, or opens another panel itself. */
    val keepsPanel: Boolean = false,
    val run: () -> Unit,
)

@Composable
fun ActionsPanel(state: MarginState, format: Boolean, pickImage: () -> Unit, share: () -> Unit) {
    val palette = LocalPalette.current
    var query by remember(format) { mutableStateOf("") }
    var confirming by remember { mutableStateOf(false) }

    fun command(icon: Int, label: String, group: String, name: String) =
        Action(icon, label, group) { state.editor.command(name) }

    val formatting = listOf(
        command(R.drawable.bold, "Bold", "Inline", "bold"),
        command(R.drawable.italic, "Italic", "Inline", "italic"),
        command(R.drawable.strikethrough, "Strikethrough", "Inline", "strike"),
        command(R.drawable.code, "Inline Code", "Inline", "code"),
        command(R.drawable.link, "Add Link", "Inline", "link"),
        command(R.drawable.heading_1, "Heading 1", "Block", "heading1"),
        command(R.drawable.heading_2, "Heading 2", "Block", "heading2"),
        command(R.drawable.heading_3, "Heading 3", "Block", "heading3"),
        command(R.drawable.text_cursor, "Body Text", "Block", "body"),
        command(R.drawable.list, "Bulleted List", "Block", "bullet"),
        command(R.drawable.list_ordered, "Numbered List", "Block", "ordered"),
        command(R.drawable.list_todo, "Task List", "Block", "task"),
        command(R.drawable.square_check, "Toggle Task", "Block", "toggle"),
        command(R.drawable.text_quote, "Quote", "Block", "quote"),
        command(R.drawable.square_code, "Code Block", "Block", "codeblock"),
        Action(R.drawable.image, "Insert Image…", "Block", run = pickImage),
    )
    val pinned = state.current?.pinned == true
    val top = listOf(
        Action(R.drawable.plus, "New Note", "Note") { state.create() },
        Action(R.drawable.copy_plus, "Duplicate Note", "Note") { state.duplicate() },
        Action(if (pinned) R.drawable.pin_off else R.drawable.pin, if (pinned) "Unpin Note" else "Pin Note", "Note") {
            state.current?.let(state::pin)
        },
        Action(R.drawable.file_text, "Browse Notes", "Note", keepsPanel = true) { state.panel = Panel.Notes },
        Action(R.drawable.share, "Share Note…", "Note", run = share),
        Action(R.drawable.type, "Format…", "Format", keepsPanel = true) { state.panel = Panel.Format },
        Action(R.drawable.panel_bottom, if (state.formatBar) "Hide Formatting Bar" else "Show Formatting Bar", "Format") {
            state.formatBar = !state.formatBar
        },
        Action(R.drawable.zoom_in, "Zoom In", "View", keepsPanel = true) { state.zoom(state.textSize + 1) },
        Action(R.drawable.zoom_out, "Zoom Out", "View", keepsPanel = true) { state.zoom(state.textSize - 1) },
        Action(R.drawable.rotate_ccw, "Actual Size", "View") { state.zoom(MarginState.DEFAULT_SIZE) },
        Action(R.drawable.arrow_left, "Previous Note", "Navigate", enabled = state.index > 0) { state.pager.slide(-1) },
        Action(R.drawable.arrow_right, "Next Note", "Navigate", enabled = state.index < state.notes.size - 1) {
            state.pager.slide(1)
        },
        Action(
            R.drawable.trash_2, if (confirming) "Tap again to delete" else "Delete Note", "Navigate", keepsPanel = true,
        ) {
            if (confirming) {
                state.panel = null
                state.delete(state.noteId)
            } else {
                confirming = true
            }
        },
        Action(R.drawable.settings, "Settings…", "Margin", keepsPanel = true) { state.panel = Panel.Settings },
    )
    val shown = when {
        query.isNotBlank() -> (if (format) formatting else top + formatting).filter { it.label.contains(query.trim(), true) }
        format -> formatting
        else -> top
    }
    Column {
        SearchField(query, "Search for actions…") { query = it }
        Column(Modifier.weight(1f, fill = false).verticalScroll(rememberScrollState()).padding(vertical = 6.dp)) {
            shown.forEachIndexed { i, action ->
                if (i > 0 && shown[i - 1].group != action.group && !format) {
                    Box(Modifier.padding(vertical = 6.dp)) { Hairline() }
                }
                if (format && (i == 0 || shown[i - 1].group != action.group)) Header(action.group)
                Row(
                    Modifier.fillMaxWidth().padding(horizontal = 6.dp).clip(RoundedCornerShape(10.dp))
                        .clickable(action.enabled, role = Role.Button) {
                            if (!action.keepsPanel) state.panel = null
                            action.run()
                        }
                        .height(44.dp).padding(horizontal = 12.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Icon(action.icon, Color(if (action.enabled) palette.icon else palette.textDisabled))
                    Spacer(Modifier.width(14.dp))
                    Label(
                        action.label, 15.sp, Color(if (action.enabled) palette.text else palette.textDisabled),
                        Modifier.weight(1f),
                    )
                    if (action.label == "Format…") Icon(R.drawable.chevron_right, Color(palette.textDim), size = 16.dp)
                }
            }
        }
    }
}

// ---- Settings ------------------------------------------------------------------------------

@Composable
fun SettingsPanel(state: MarginState) {
    val palette = LocalPalette.current
    Column(Modifier.verticalScroll(rememberScrollState()).padding(bottom = 16.dp)) {
        Header("Appearance")
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 16.dp).clip(RoundedCornerShape(12.dp))
                .background(Color(palette.hairline)).padding(3.dp),
        ) {
            for ((value, label) in listOf("system" to "System", "light" to "Light", "dark" to "Dark")) {
                val on = state.appearance == value
                Box(
                    Modifier.weight(1f).clip(RoundedCornerShape(9.dp))
                        .background(if (on) Color(palette.pressed) else Color.Transparent)
                        .clickable(role = Role.RadioButton) { state.appearance = value }
                        .semantics { selected = on }.padding(vertical = 10.dp),
                    contentAlignment = Alignment.Center,
                ) { Label(label, 14.sp, Color(if (on) palette.text else palette.textDim)) }
            }
        }
        Header("Light theme")
        Themes(state.themes.filter { !it.dark }, state.lightTheme) { state.lightTheme = it }
        Header("Dark theme")
        Themes(state.themes.filter { it.dark }, state.darkTheme) { state.darkTheme = it }
        Header("Window")
        SwitchRow(
            "Glass background",
            if (state.blurAvailable) "The blurred wallpaper shows through" else "Off while Android's blur is unavailable",
            state.glass,
        ) { state.glass = it }
        Header("Editor")
        SwitchRow("Formatting bar", null, state.formatBar) { state.formatBar = it }
        Row(Modifier.fillMaxWidth().padding(start = 18.dp, end = 12.dp), verticalAlignment = Alignment.CenterVertically) {
            Label("Text size", 15.sp, Color(palette.text), Modifier.weight(1f))
            IconButton(R.drawable.zoom_out, "Smaller") { state.zoom(state.textSize - 1) }
            Label("${state.textSize.roundToInt()}", 15.sp, Color(palette.textDim))
            IconButton(R.drawable.zoom_in, "Larger") { state.zoom(state.textSize + 1) }
        }
    }
}

@Composable
private fun Themes(themes: List<Palette>, chosen: String, onChoose: (String) -> Unit) {
    val palette = LocalPalette.current
    Row(
        Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = 16.dp),
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        for (theme in themes) {
            val on = theme.name == chosen
            val shape = RoundedCornerShape(12.dp)
            Column(
                Modifier.width(112.dp).clip(shape).clickable(role = Role.RadioButton) { onChoose(theme.name) }
                    .semantics { selected = on },
            ) {
                Row(
                    Modifier.fillMaxWidth().height(60.dp).background(Color(theme.surface), shape)
                        .border(if (on) 2.dp else 1.dp, Color(if (on) palette.accent else palette.popoverBorder), shape)
                        .padding(horizontal = 12.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Box(Modifier.size(12.dp).background(Color(theme.checkbox), RoundedCornerShape(4.dp)))
                    Label("5 × 3", 12.sp, Color(theme.text), Modifier.padding(start = 6.dp).weight(1f))
                    Label("15", 12.sp, Color(theme.result))
                }
                Label(
                    theme.name, 12.sp, Color(if (on) palette.text else palette.textDim),
                    Modifier.padding(start = 2.dp, top = 5.dp, bottom = 4.dp),
                )
            }
        }
    }
}

@Composable
private fun SwitchRow(label: String, detail: String?, on: Boolean, onChange: (Boolean) -> Unit) {
    val palette = LocalPalette.current
    Row(
        Modifier.fillMaxWidth().clickable(role = Role.Switch) { onChange(!on) }.semantics { selected = on }
            .padding(horizontal = 18.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Label(label, 15.sp, Color(palette.text))
            if (detail != null) Label(detail, 12.5.sp, Color(palette.textDim), Modifier.padding(top = 2.dp))
        }
        Box(
            Modifier.size(44.dp, 26.dp).background(Color(if (on) palette.accent else palette.pressed), CircleShape).padding(3.dp),
            contentAlignment = if (on) Alignment.CenterEnd else Alignment.CenterStart,
        ) { Box(Modifier.size(20.dp).background(if (on) Color(palette.checkMark) else Color(palette.icon), CircleShape)) }
    }
}
