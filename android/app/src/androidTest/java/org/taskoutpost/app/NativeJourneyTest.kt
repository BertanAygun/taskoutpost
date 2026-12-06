package org.taskoutpost.app

import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performScrollToNode
import androidx.compose.ui.test.performTextClearance
import androidx.compose.ui.test.performTextInput
import androidx.test.core.app.ApplicationProvider
import androidx.test.platform.app.InstrumentationRegistry
import java.time.LocalDate
import java.util.concurrent.atomic.AtomicReference
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test

class NativeJourneyTest {
    @get:Rule val compose = createComposeRule()

    @Test
    fun realApiBrowserApprovalRecurringTasksProfileAdminAndRevocation() {
        val args = InstrumentationRegistry.getArguments()
        val server =
            requireNotNull(args.getString("server")).also {
                require(it.isNotBlank()) { "Run through tests/native/run.mjs android" }
            }
        val today = requireNotNull(args.getString("today")).also { require(it.isNotBlank()) }
        val next = LocalDate.parse(today).plusDays(2).toString()
        val store =
            SecureCredentials(ApplicationProvider.getApplicationContext(), "outpost-ui-test")
        store.clear(server)
        val browser = AtomicReference<String>()
        lateinit var controller: AppController
        compose.setContent {
            val scope = rememberCoroutineScope()
            controller = remember { AppController(scope, store, true, server) }
            OutpostContent(controller) { browser.set(it) }
        }
        compose.onNodeWithText("Sign in", useUnmergedTree = true).performClick()
        compose.waitUntil(20_000) { browser.get() != null }
        val http = OkHttpClient.Builder().followRedirects(false).build()
        val nativeCookie =
            http.newCall(Request.Builder().url(browser.get()).build()).execute().use {
                assertEquals(303, it.code)
                requireNotNull(it.header("Set-Cookie")).substringBefore(';')
            }
        http
            .newCall(
                Request.Builder()
                    .url("$server/api/v1/native/request")
                    .header("Cookie", "${args.getString("web_cookie")}; $nativeCookie")
                    .header("Origin", server)
                    .header("X-CSRF-Token", requireNotNull(args.getString("web_csrf")))
                    .post("".toRequestBody())
                    .build()
            )
            .execute()
            .use { assertEquals(204, it.code) }
        compose.waitUntil(20_000) {
            controller.state.value.user != null && !controller.state.value.busy
        }
        assertNotNull(store.read(server))
        compose.onNodeWithText("Confirm timezone").performClick()
        compose.waitUntil(20_000) {
            controller.state.value.user?.timezone != null && !controller.state.value.busy
        }
        compose.onNodeWithText("What needs doing?").performTextInput("Water plants every! 2 days")
        compose.onNodeWithText("Preview").performClick()
        compose.waitUntil(20_000) {
            controller.state.value.preview != null && !controller.state.value.busy
        }
        assertEquals(today, controller.state.value.preview?.dueDate)
        compose.onNodeWithText("Every! 2 days (after completion)").assertExists()
        compose.onNodeWithText("Confirm").performClick()
        compose.waitUntil(20_000) {
            controller.state.value.today.size == 1 && !controller.state.value.busy
        }
        val tasks = compose.onNodeWithTag("tasks-list")
        tasks.performScrollToNode(hasText("Complete Water plants"))
        compose.onNodeWithText("Complete Water plants").performClick()
        compose.waitUntil(20_000) {
            controller.state.value.history.any { it.status == OccurrenceStatus.COMPLETED } &&
                !controller.state.value.busy
        }
        compose.onNodeWithText("Next: $next").assertExists()
        assertEquals(next, controller.state.value.upcoming.single().dueDate)
        assertTrue(controller.state.value.today.isEmpty())
        tasks.performScrollToNode(hasText("Completed: ", substring = true))
        compose.onNodeWithText("Completed: ", substring = true).assertExists()
        compose.onNodeWithText("Profile", useUnmergedTree = true).performClick()
        compose.onNodeWithText("Display name").performTextClearance()
        compose.onNodeWithText("Display name").performTextInput("Android Admin")
        compose.onNodeWithText("Save profile").performClick()
        compose.waitUntil(20_000) {
            controller.state.value.user?.displayName == "Android Admin" &&
                !controller.state.value.busy
        }
        compose.onNodeWithText("Profile saved.").assertExists()
        compose.onNodeWithText("Users", useUnmergedTree = true).performClick()
        compose.onNodeWithText("Approve Member User").performScrollTo().performClick()
        compose.waitUntil(20_000) {
            controller.state.value.users.any {
                it.displayName == "Member User" && it.status == AccountStatus.ACTIVE
            } && !controller.state.value.busy
        }
        compose.onNodeWithText("Disable Member User").performScrollTo().performClick()
        compose.waitUntil(20_000) {
            controller.state.value.users.any {
                it.displayName == "Member User" && it.status == AccountStatus.DISABLED
            } && !controller.state.value.busy
        }
        compose.onNodeWithText("Disable Android Admin").performScrollTo().performClick()
        compose.waitUntil(20_000) {
            controller.state.value.error?.contains("last active admin") == true &&
                !controller.state.value.busy
        }
        compose.onNodeWithText("Sign out", useUnmergedTree = true).performClick()
        compose.waitUntil(20_000) {
            controller.state.value.user == null && !controller.state.value.busy
        }
        assertNull(store.read(server))
    }
}
