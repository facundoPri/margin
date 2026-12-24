package dev.margin.app

import android.app.PendingIntent
import android.content.Intent
import android.content.res.Configuration
import android.os.Build
import android.os.Bundle
import android.service.quicksettings.TileService
import android.view.KeyEvent
import android.view.WindowManager
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts.PickVisualMedia
import androidx.compose.runtime.LaunchedEffect
import androidx.core.view.WindowCompat
import java.util.function.Consumer

class MainActivity : ComponentActivity() {
    private lateinit var state: MarginState
    private var blurListener: Consumer<Boolean>? = null

    /** The note an image is being picked for. */
    private var imageNote = ""
    private val picker = registerForActivityResult(PickVisualMedia()) { uri ->
        val id = imageNote
        if (uri != null) Images.import(this, id, uri) { path ->
            if (path != null && state.noteId == id) state.editor.command("line", "![]($path)")
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        window.isNavigationBarContrastEnforced = false
        state = MarginState(this, isDark(resources.configuration))
        if (Build.VERSION.SDK_INT >= 31) {
            val listener = Consumer<Boolean> { state.blurAvailable = it }
            blurListener = listener
            windowManager.addCrossWindowBlurEnabledListener(mainExecutor, listener)
        }
        setContent {
            val palette = state.palette
            val glass = state.glass && palette.glass && state.blurAvailable
            LaunchedEffect(palette, glass) {
                state.applyPalette()
                applyWindow(palette, glass)
            }
            MarginScreen(state, glass, ::pickImage, ::share)
        }
        if (savedInstanceState == null) handle(intent)
    }

    /** The blurred wallpaper behind the window, or none. */
    private fun applyWindow(palette: Palette, glass: Boolean) {
        val wallpaper = WindowManager.LayoutParams.FLAG_SHOW_WALLPAPER
        if (glass) window.addFlags(wallpaper) else window.clearFlags(wallpaper)
        if (Build.VERSION.SDK_INT >= 31) {
            window.setBackgroundBlurRadius(if (glass) (36 * resources.displayMetrics.density).toInt() else 0)
        }
        WindowCompat.getInsetsController(window, window.decorView).run {
            isAppearanceLightStatusBars = !palette.dark
            isAppearanceLightNavigationBars = !palette.dark
        }
    }

    private fun pickImage() {
        state.save()
        imageNote = state.noteId
        picker.launch(PickVisualMediaRequest(PickVisualMedia.ImageOnly))
    }

    private fun share() {
        val send = Intent(Intent.ACTION_SEND).setType("text/plain")
            .putExtra(Intent.EXTRA_SUBJECT, state.title)
            .putExtra(Intent.EXTRA_TEXT, state.editor.text.toString())
        startActivity(Intent.createChooser(send, null))
    }

    private fun handle(intent: Intent) {
        when (intent.action) {
            NEW_NOTE -> state.create()
            SEARCH -> state.panel = Panel.Notes
            Intent.ACTION_SEND -> intent.getStringExtra(Intent.EXTRA_TEXT)?.let(state::create)
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        handle(intent)
    }

    override fun onPause() {
        super.onPause()
        state.save()
    }

    override fun onDestroy() {
        super.onDestroy()
        if (Build.VERSION.SDK_INT >= 31) blurListener?.let(windowManager::removeCrossWindowBlurEnabledListener)
    }

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        state.systemDark = isDark(newConfig)
        // The font size or the screen density may have changed.
        state.applyPalette()
    }

    /** Shortcuts while the note has no focus; the editor sees them first otherwise. */
    override fun onKeyShortcut(code: Int, event: KeyEvent): Boolean =
        (event.isCtrlPressed && state.shortcut(event)) || super.onKeyShortcut(code, event)

    private fun isDark(config: Configuration) =
        config.uiMode and Configuration.UI_MODE_NIGHT_MASK == Configuration.UI_MODE_NIGHT_YES

    companion object {
        const val NEW_NOTE = "dev.margin.app.NEW_NOTE"
        const val SEARCH = "dev.margin.app.SEARCH"
    }
}

/** The Quick Settings tile: Margin from anywhere, like the desktop's global shortcut. */
class MarginTile : TileService() {
    override fun onClick() {
        val open = Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        unlockAndRun {
            if (Build.VERSION.SDK_INT >= 34) {
                startActivityAndCollapse(PendingIntent.getActivity(this, 0, open, PendingIntent.FLAG_IMMUTABLE))
            } else {
                @Suppress("DEPRECATION", "StartActivityAndCollapseDeprecated")
                startActivityAndCollapse(open)
            }
        }
    }
}
