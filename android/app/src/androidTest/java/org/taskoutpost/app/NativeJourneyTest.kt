package org.taskoutpost.app

import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performScrollToNode
import androidx.compose.ui.test.performTextClearance
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.printToString
import androidx.test.core.app.ApplicationProvider
import androidx.test.platform.app.InstrumentationRegistry
import java.time.LocalDate
import java.util.concurrent.atomic.AtomicReference
import okhttp3.MediaType.Companion.toMediaType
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
        val tomorrow = LocalDate.parse(today).plusDays(1).toString()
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
        fun preview(text: String, label: String) {
            compose.onNodeWithText("What needs doing?").performTextInput(text)
            compose.onNodeWithText("Preview").performClick()
            compose.waitUntil(20_000) {
                controller.state.value.preview != null && !controller.state.value.busy
            }
            assertEquals(today, controller.state.value.preview?.dueDate)
            runCatching { compose.onNodeWithTag("tasks-list").performScrollToNode(hasText(label)) }
                .onFailure {
                    throw AssertionError(
                        "Preview '$label' is not shown:\n" + compose.onRoot().printToString(),
                        it,
                    )
                }
            compose.onNodeWithText(label).assertExists()
        }
        fun confirm(count: Int) {
            // The preview card can be taller than the list viewport on small screens.
            compose.onNodeWithText("Confirm").performScrollTo().performClick()
            runCatching {
                    compose.waitUntil(20_000) {
                        controller.state.value.today.size == count &&
                            controller.state.value.preview == null &&
                            !controller.state.value.busy
                    }
                }
                .onFailure {
                    val state = controller.state.value
                    throw AssertionError(
                        "Confirmation did not show $count task(s) for today. " +
                            "Today: ${state.today.map { it.title }}, preview: ${state.preview}, " +
                            "busy: ${state.busy}, error: ${state.error}, notice: ${state.notice}\n" +
                            compose.onRoot().printToString(),
                        it,
                    )
                }
        }
        val jsonType = "application/json".toMediaType()
        fun setClock(now: String) {
            http
                .newCall(
                    Request.Builder()
                        .url("$server/test/clock")
                        .post("""{"now":"$now"}""".toRequestBody(jsonType))
                        .build()
                )
                .execute()
                .use { assertEquals(204, it.code) }
        }
        preview("Water plants every! 2 days", "Every! 2 days (after completion)")
        confirm(1)
        preview("Pay bill today", "Does not repeat")
        confirm(2)
        preview("Take vitamins every 1 day", "Every day")
        confirm(3)
        val tasks = compose.onNodeWithTag("tasks-list")
        tasks.performScrollToNode(hasText("Complete Water plants"))
        compose.onNodeWithText("Complete Water plants").performClick()
        compose.waitUntil(20_000) {
            controller.state.value.history.any { it.status == OccurrenceStatus.COMPLETED } &&
                !controller.state.value.busy
        }
        compose.onNodeWithText("Next: $next").assertExists()
        assertEquals(
            next,
            controller.state.value.upcoming.single { it.title == "Water plants" }.dueDate,
        )
        assertTrue(controller.state.value.today.none { it.title == "Water plants" })
        fun openTab(name: String) {
            compose.onNodeWithTag("tab-$name").performClick()
            compose.waitForIdle()
        }
        fun waitForTag(tag: String?) {
            compose.waitUntil(20_000) {
                controller.state.value.tagFilter == tag && !controller.state.value.busy
            }
        }
        openTab("upcoming")
        tasks.performScrollToNode(hasText("Due: $next"))
        compose.onNodeWithText("Due: $next").assertExists()
        openTab("history")
        tasks.performScrollToNode(hasText("Completed: ", substring = true))
        compose.onNodeWithText("Completed: ", substring = true).assertExists()
        openTab("today")
        preview("Feed cat #Home", "Tags: #home")
        confirm(3)
        tasks.performScrollToNode(hasText("#home"))
        compose.onNodeWithText("#home").assertExists()
        compose.onNodeWithText("#home (1)").performClick()
        waitForTag("home")
        assertEquals(listOf("Feed cat"), controller.state.value.today.map { it.title })
        assertTrue(controller.state.value.overdue.isEmpty())
        openTab("upcoming")
        compose.onNodeWithText("Nothing scheduled ahead.").assertExists()
        openTab("history")
        compose.onNodeWithText("Finished and missed tasks will stay here.").assertExists()
        assertEquals("home", controller.state.value.tagFilter)
        openTab("today")
        compose.onNodeWithText("All tags").performClick()
        waitForTag(null)
        assertEquals(3, controller.state.value.today.size)
        openTab("tags")
        compose
            .onNodeWithText("Choose a tag to see its overdue, today, and upcoming tasks.")
            .assertExists()
        openTab("today")
        tasks.performScrollToNode(hasText("#home"))
        compose.onAllNodesWithText("#home").onFirst().performClick()
        waitForTag("home")
        assertEquals(Tab.TAGS, controller.state.value.tab)
        tasks.performScrollToNode(hasText("Complete Feed cat"))
        compose.onNodeWithText("Complete Feed cat").performClick()
        compose.waitUntil(20_000) {
            controller.state.value.history.any {
                it.title == "Feed cat" && it.status == OccurrenceStatus.COMPLETED
            } && !controller.state.value.busy
        }
        assertEquals(
            listOf("home"),
            controller.state.value.history.single { it.title == "Feed cat" }.tags,
        )
        openTab("today")
        compose.onNodeWithText("All tags").performClick()
        waitForTag(null)
        setClock("${tomorrow}T12:00:00Z")
        compose.onNodeWithText("Refresh").performClick()
        compose.waitUntil(20_000) {
            controller.state.value.todayDate == tomorrow && !controller.state.value.busy
        }
        assertNull(controller.state.value.error)
        val overdue = controller.state.value.overdue.single()
        assertEquals("Pay bill", overdue.title)
        assertEquals(today, overdue.dueDate)
        assertTrue(
            controller.state.value.history.any {
                it.title == "Take vitamins" &&
                    it.dueDate == today &&
                    it.status == OccurrenceStatus.NOT_DONE
            }
        )
        val vitamins = controller.state.value.today.single()
        assertEquals("Take vitamins", vitamins.title)
        assertEquals(tomorrow, vitamins.dueDate)
        tasks.performScrollToNode(hasText("Complete Pay bill"))
        compose.onNodeWithText("Complete Pay bill").assertExists()
        tasks.performScrollToNode(hasText("Complete Take vitamins"))
        compose.onNodeWithText("Complete Take vitamins").assertExists()
        openTab("history")
        tasks.performScrollToNode(hasText("Not done"))
        compose.onNodeWithText("Not done").assertExists()
        setClock("${today}T12:00:00Z")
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
        assertNull(controller.state.value.tagFilter)
    }
}
