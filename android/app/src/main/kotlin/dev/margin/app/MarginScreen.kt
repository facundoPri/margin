package dev.margin.app

import androidx.activity.compose.BackHandler
import androidx.annotation.DrawableRes
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.isImeVisible
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.blur
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView

val LocalPalette = staticCompositionLocalOf<Palette> { error("no palette") }

/** How much of the theme's surface covers the blurred wallpaper. */
private const val VEIL = 0.84f

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun MarginScreen(state: MarginState, glass: Boolean, pickImage: () -> Unit, share: () -> Unit) {
    val palette = state.palette
    val keyboard = WindowInsets.isImeVisible
    LaunchedEffect(keyboard) {
        // Closing the keyboard ends editing: markers hide and a swipe flips notes again.
        if (state.keyboard && !keyboard && state.panel == null) state.pager.requestFocus()
        state.keyboard = keyboard
    }
    BackHandler(state.panel != null) {
        state.panel = if (state.panel == Panel.Format) Panel.Actions else null
    }
    LaunchedEffect(state.panel) {
        if (state.panel != null) {
            state.save()
            state.hideKeyboard()
        }
    }
    CompositionLocalProvider(LocalPalette provides palette) {
        Box(
            Modifier.fillMaxSize()
                .background(Color(palette.surface).copy(alpha = if (glass) VEIL else 1f))
                .windowInsetsPadding(WindowInsets.safeDrawing),
        ) {
            Box(Modifier.fillMaxSize().blur(if (state.panel != null) 14.dp else 0.dp)) {
                Column(Modifier.fillMaxSize()) {
                    TitleBar(state)
                    AndroidView({ state.pager }, Modifier.fillMaxWidth().weight(1f))
                }
                FormatPill(state, keyboard, pickImage)
            }
            Panels(state, pickImage, share)
        }
    }
}

@Composable
private fun TitleBar(state: MarginState) {
    val palette = LocalPalette.current
    Box(Modifier.fillMaxWidth().height(52.dp).padding(horizontal = 10.dp)) {
        IconButton(R.drawable.file_text, "Notes", Modifier.align(Alignment.CenterStart)) { state.panel = Panel.Notes }
        Label(
            state.title, 13.sp, Color(palette.title),
            Modifier.align(Alignment.Center).padding(horizontal = 92.dp),
            weight = FontWeight.Medium, align = TextAlign.Center,
        )
        Row(Modifier.align(Alignment.CenterEnd)) {
            IconButton(R.drawable.command, "Actions") { state.panel = Panel.Actions }
            IconButton(R.drawable.plus, "New note") { state.create() }
        }
    }
}

// ---- Formatting pill -------------------------------------------------------------------

private class Tool(@param:DrawableRes val icon: Int, val label: String, val command: String)

private val tools = listOf(
    listOf(
        Tool(R.drawable.list_todo, "Task list", "task"),
        Tool(R.drawable.list, "Bulleted list", "bullet"),
        Tool(R.drawable.list_ordered, "Numbered list", "ordered"),
    ),
    listOf(
        Tool(R.drawable.heading_1, "Heading 1", "heading1"),
        Tool(R.drawable.heading_2, "Heading 2", "heading2"),
        Tool(R.drawable.heading_3, "Heading 3", "heading3"),
    ),
    listOf(
        Tool(R.drawable.bold, "Bold", "bold"),
        Tool(R.drawable.italic, "Italic", "italic"),
        Tool(R.drawable.strikethrough, "Strikethrough", "strike"),
        Tool(R.drawable.code, "Inline code", "code"),
        Tool(R.drawable.link, "Link", "link"),
    ),
    listOf(
        Tool(R.drawable.square_code, "Code block", "codeblock"),
        Tool(R.drawable.text_quote, "Quote", "quote"),
    ),
    listOf(
        Tool(R.drawable.arrow_left, "Outdent", "outdent"),
        Tool(R.drawable.arrow_right, "Indent", "indent"),
    ),
)

/** The floating pill at the bottom right: the formatting commands while typing, else the word count. */
@Composable
private fun BoxScope.FormatPill(state: MarginState, keyboard: Boolean, pickImage: () -> Unit) {
    val palette = LocalPalette.current
    val shape = RoundedCornerShape(22.dp)
    Row(
        Modifier.align(Alignment.BottomEnd).padding(10.dp).height(44.dp)
            .shadow(10.dp, shape, ambientColor = Color.Black, spotColor = Color.Black)
            .background(Color(palette.popover).copy(alpha = 0.97f), shape)
            .border(1.dp, Color(palette.popoverBorder), shape)
            .clip(shape).padding(horizontal = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (!state.formatBar) {
            IconButton(R.drawable.type, "Show formatting bar", size = 36.dp) { state.formatBar = true }
            return@Row
        }
        if (keyboard) {
            Row(
                Modifier.weight(1f, fill = false).horizontalScroll(rememberScrollState()),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                IconButton(R.drawable.rotate_ccw, "Undo", size = 36.dp, enabled = state.canUndo) { state.editor.undo() }
                IconButton(R.drawable.rotate_cw, "Redo", size = 36.dp, enabled = state.canRedo) { state.editor.redo() }
                for (group in tools) {
                    Separator()
                    for (tool in group) {
                        IconButton(tool.icon, tool.label, size = 36.dp, active = tool.command in state.formats) {
                            state.editor.command(tool.command)
                        }
                    }
                }
                Separator()
                IconButton(R.drawable.image, "Insert image", size = 36.dp, onClick = pickImage)
            }
            Separator()
        } else {
            Label(
                "Aa", 14.sp, Color(palette.icon),
                Modifier.clip(RoundedCornerShape(18.dp)).clickable(onClickLabel = "Write") { state.write() }
                    .padding(horizontal = 12.dp, vertical = 8.dp),
                weight = FontWeight.SemiBold,
            )
            Separator()
            val words = if (state.words == 1) "1 word" else "${state.words} words"
            Label(words, 12.5.sp, Color(palette.textDim), Modifier.padding(horizontal = 10.dp))
        }
        IconButton(R.drawable.x, "Hide formatting bar", size = 36.dp) { state.formatBar = false }
    }
}

@Composable
private fun Separator() =
    Box(Modifier.padding(horizontal = 4.dp).size(1.dp, 20.dp).background(Color(LocalPalette.current.popoverBorder)))

// ---- Panels ------------------------------------------------------------------------------

@Composable
private fun BoxScope.Panels(state: MarginState, pickImage: () -> Unit, share: () -> Unit) {
    val palette = LocalPalette.current
    // Keeps the closing panel's content while it fades out.
    var shown by remember { mutableStateOf(Panel.Notes) }
    state.panel?.let { shown = it }
    if (state.panel != null) {
        Box(Modifier.fillMaxSize().pointerInput(Unit) { detectTapGestures { state.panel = null } })
    }
    val origin = TransformOrigin(0.5f, 0f)
    AnimatedVisibility(
        state.panel != null,
        Modifier.align(Alignment.TopCenter).padding(start = 12.dp, end = 12.dp, top = 46.dp, bottom = 12.dp),
        enter = fadeIn(tween(120)) + scaleIn(tween(160), 0.97f, origin),
        exit = fadeOut(tween(90)) + scaleOut(tween(90), 0.98f, origin),
    ) {
        val shape = RoundedCornerShape(20.dp)
        Box(
            Modifier.widthIn(max = 440.dp).fillMaxWidth()
                .shadow(24.dp, shape, ambientColor = Color.Black, spotColor = Color.Black)
                .background(Color(palette.popover).copy(alpha = 0.97f), shape)
                .border(1.dp, Color(palette.popoverBorder), shape)
                .clip(shape)
                // Touches between rows stay in the panel.
                .pointerInput(Unit) { detectTapGestures { } },
        ) {
            when (shown) {
                Panel.Notes -> NotesPanel(state)
                Panel.Actions -> ActionsPanel(state, format = false, pickImage, share)
                Panel.Format -> ActionsPanel(state, format = true, pickImage, share)
                Panel.Settings -> SettingsPanel(state)
            }
        }
    }
}

// ---- Shared pieces -------------------------------------------------------------------------

@Composable
fun Label(
    text: String,
    size: TextUnit,
    color: Color,
    modifier: Modifier = Modifier,
    weight: FontWeight = FontWeight.Normal,
    align: TextAlign = TextAlign.Start,
    lines: Int = 1,
) = BasicText(
    text, modifier,
    style = TextStyle(color = color, fontSize = size, fontWeight = weight, textAlign = align),
    maxLines = lines, overflow = TextOverflow.Ellipsis,
)

@Composable
fun Icon(@DrawableRes icon: Int, color: Color, modifier: Modifier = Modifier, size: Dp = 18.dp) =
    Image(painterResource(icon), null, modifier.size(size), colorFilter = ColorFilter.tint(color))

@Composable
fun IconButton(
    @DrawableRes icon: Int,
    label: String,
    modifier: Modifier = Modifier,
    size: Dp = 44.dp,
    active: Boolean = false,
    enabled: Boolean = true,
    color: Color = Color(LocalPalette.current.icon),
    onClick: () -> Unit,
) {
    val palette = LocalPalette.current
    val tint = when {
        !enabled -> Color(palette.textDisabled)
        active -> Color(palette.accent)
        else -> color
    }
    Box(
        modifier.size(size).clip(RoundedCornerShape(10.dp))
            .background(if (active) Color(palette.accentWash) else Color.Transparent)
            .clickable(enabled, onClickLabel = label, role = Role.Button, onClick = onClick)
            .semantics { selected = active },
        contentAlignment = Alignment.Center,
    ) {
        Image(painterResource(icon), label, Modifier.size(18.dp), colorFilter = ColorFilter.tint(tint))
    }
}
