package dev.margin.app

import android.content.Intent
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.v2.createEmptyComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.test.core.app.ActivityScenario
import androidx.test.core.app.ApplicationProvider
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.File

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
class MainActivityTest {
    @get:Rule
    val compose = createEmptyComposeRule()

    private val app get() = ApplicationProvider.getApplicationContext<android.app.Application>()

    private fun notes() = File(app.filesDir, "notes").listFiles { file -> file.extension == "md" }!!
        .map { it.readText() }

    @Test
    fun `starts on the welcome note and opens every panel`() {
        ActivityScenario.launch(MainActivity::class.java).use {
            compose.onNodeWithText("Welcome to Margin").assertIsDisplayed()
            compose.onNodeWithContentDescription("Notes").performClick()
            compose.onNode(hasText("Current", substring = true)).assertExists()
            it.onActivity { activity -> activity.onBackPressedDispatcher.onBackPressed() }
            compose.onNodeWithContentDescription("Actions").performClick()
            compose.onNodeWithText("Format…").performScrollTo().performClick()
            compose.onNodeWithText("Code Block").assertExists()
            it.onActivity { activity -> activity.onBackPressedDispatcher.onBackPressed() }
            compose.onNodeWithText("Settings…").performScrollTo().performClick()
            compose.onNodeWithText("Tokyo Night").performScrollTo().performClick()
            compose.onNodeWithText("Dark").performScrollTo().performClick()
        }
        val saved = app.getSharedPreferences("settings", 0)
        assertEquals("Tokyo Night", saved.getString("dark_theme", null))
        assertEquals("dark", saved.getString("appearance", null))
    }

    @Test
    fun `shared text becomes a note, saved as a plain file`() {
        val share = Intent(app, MainActivity::class.java).setAction(Intent.ACTION_SEND)
            .putExtra(Intent.EXTRA_TEXT, "# Shared\n2 + 2")
        ActivityScenario.launch<MainActivity>(share).use {
            compose.onNodeWithText("Shared").assertIsDisplayed()
        }
        assertEquals(2, notes().size)
        assertTrue("# Shared\n2 + 2" in notes())
    }
}
