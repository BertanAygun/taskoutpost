package org.taskoutpost.app

import java.net.InetAddress
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonElement
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import org.junit.Assert.*
import org.junit.Test

private const val RECURRENCE_JSON =
    """{"mode":"after_completion","interval":{"count":2,"unit":"day"}}"""

private fun occurrenceJson(
    id: String,
    status: String,
    completedAt: String = "null",
    tags: String = "[]",
) =
    """{"id":"$id","definition_id":"def-1","revision_id":"rev-1","title":"Water plants","due_date":"2027-03-10","status":"$status","created_at":"2027-03-10T12:00:00.000Z","completed_at":$completedAt,"closed_at":null,"closure_reason":null,"recurrence":$RECURRENCE_JSON,"tags":$tags}"""

private fun json(text: String): JsonElement = Json.parseToJsonElement(text)

private fun testApi(server: MockWebServer) =
    HttpOutpostApi(server.url("/").toString().trimEnd('/')).apply {
        token = "test-native-credential"
    }

private suspend fun apiError(block: suspend () -> Unit): ApiException {
    try {
        block()
    } catch (error: ApiException) {
        return error
    }
    throw AssertionError("Expected an API error")
}

private class MemoryStore(var token: String?) : CredentialStore {
    override fun read(server: String) = token

    override fun write(server: String, token: String) {
        this.token = token
    }

    override fun clear(server: String) {
        token = null
    }

    override fun saveServer(server: String) {}
}

private class FakeApi : OutpostApi {
    override var token: String? = null
    val keys = mutableListOf<String>()
    val created = mutableListOf<TaskPreview>()
    val queries = mutableListOf<Pair<OccurrenceView, String?>>()
    val createErrors = mutableListOf(ApiException(503, "Busy. Please retry.", "schedule_catch_up"))
    private val recurrence =
        Recurrence(RecurrenceMode.AFTER_COMPLETION, Interval(2, IntervalUnit.DAY))
    private val user =
        User(
            "user-1",
            "Test User",
            "user@example.test",
            Role.MEMBER,
            AccountStatus.ACTIVE,
            "2027-03-10T12:00:00.000Z",
            "Europe/Istanbul",
        )
    private val occurrence =
        Occurrence(
            id = "occ-1",
            definitionId = "def-1",
            revisionId = "rev-1",
            title = "Water plants",
            dueDate = "2027-03-10",
            status = OccurrenceStatus.PENDING,
            createdAt = "2027-03-10T12:00:00.000Z",
            recurrence = recurrence,
        )

    override suspend fun start(challenge: String): NativeStart = error("Not used")

    override suspend fun redeem(id: String, verifier: String): Credential? = null

    override suspend fun me(): User = user

    override suspend fun updateTimezone(timezone: String): User = user.copy(timezone = timezone)

    override suspend fun preview(text: String): TaskPreview =
        TaskPreview(
            title = text.substringBefore(" every"),
            dueDate = "2027-03-10",
            recurrence = recurrence,
            timezone = "Europe/Istanbul",
            today = "2027-03-10",
            dates = listOf(PreviewDate("2027-03-10", false), PreviewDate("2027-03-12", true)),
            tags = text.split(" ").filter { it.startsWith("#") }.map { it.drop(1).lowercase() },
        )

    override suspend fun createDefinition(preview: TaskPreview, idempotencyKey: String): Created {
        keys += idempotencyKey
        created += preview
        if (createErrors.isNotEmpty()) throw createErrors.removeAt(0)
        return Created(occurrence)
    }

    override suspend fun occurrences(view: OccurrenceView, tag: String?): OccurrenceList {
        queries += view to tag
        val items = if (tag == null || tag == "home") listOf(occurrence) else emptyList()
        return OccurrenceList(items, "2027-03-10", "Europe/Istanbul", "2027-03-10T12:00:00.000Z")
    }

    override suspend fun tags(): List<TagSummary> = listOf(TagSummary("home", 1))

    override suspend fun complete(id: String): Completion =
        Completion(occurrence.copy(status = OccurrenceStatus.COMPLETED), null, "2027-03-12")

    override suspend fun profile(name: String): User = user

    override suspend fun users(): List<User> = emptyList()

    override suspend fun updateUser(id: String, role: Role, status: AccountStatus): User = user

    override suspend fun logout() {}
}

class ApiTest {
    @Test
    fun revokedSessionClearsStoredCredentialAndPrivateScreen() = runTest {
        MockWebServer().use { server ->
            server.start(InetAddress.getByName("127.0.0.1"), 0)
            server.enqueue(
                MockResponse()
                    .setResponseCode(401)
                    .setBody("""{"error":"Authentication required"}""")
            )
            val store =
                object : CredentialStore {
                    var token: String? = "expired-test-credential"

                    override fun read(server: String) = token

                    override fun write(server: String, token: String) {
                        this.token = token
                    }

                    override fun clear(server: String) {
                        token = null
                    }

                    override fun saveServer(server: String) {}
                }
            val controller = AppController(this, store, true, "http://127.0.0.1:${server.port}/")
            controller.restore().join()
            assertNull("Operation error: ${controller.state.value.error}", store.token)
            assertNull(controller.state.value.user)
            assertTrue(controller.state.value.today.isEmpty())
            assertEquals("Authentication required", controller.state.value.error)
        }
    }

    @Test
    fun serverOriginsAndBrowserHandoffsCannotDowngradeOrRedirectCredentials() {
        assertEquals(
            "https://tasks.example.test",
            ServerAddress.parse("https://tasks.example.test/", false),
        )
        assertEquals("http://127.0.0.1:3000", ServerAddress.parse("http://127.0.0.1:3000", true))
        for (value in
            listOf(
                "http://tasks.example.test",
                "https://user:pass@tasks.example.test",
                "https://tasks.example.test/path",
                "https://tasks.example.test?x=1",
                "https://tasks.example.test/#x",
                "http://127.0.0.1:3000",
            )) {
            assertThrows(Exception::class.java) { ServerAddress.parse(value, false) }
        }
        assertThrows(IllegalArgumentException::class.java) {
            ServerAddress.verifyBrowserUrl(
                "https://tasks.example.test",
                "https://evil.example/auth/native/code",
            )
        }
        assertEquals(
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM",
            Pkce.challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
        )
    }

    @Test
    fun nativeRequestsSendBearerWithoutCookiesAndParseCompletion() = runTest {
        MockWebServer().use { server ->
            val completed = occurrenceJson("occ-1", "completed", "\"2027-03-10T13:00:00.000Z\"")
            server.enqueue(
                MockResponse()
                    .setBody(
                        """{"occurrence":$completed,"next_occurrence":${occurrenceJson("occ-2", "pending")},"next_due_date":"2027-03-12"}"""
                    )
            )
            val api = testApi(server)
            val completion = api.complete("occ-1")
            assertEquals("2027-03-10T13:00:00.000Z", completion.occurrence.completedAt)
            assertEquals(OccurrenceStatus.COMPLETED, completion.occurrence.status)
            assertEquals("occ-2", completion.nextOccurrence?.id)
            assertEquals("2027-03-12", completion.nextDueDate)
            val request = server.takeRequest()
            assertEquals("POST", request.method)
            assertEquals("/api/v1/occurrences/occ-1/complete", request.path)
            assertEquals("Bearer test-native-credential", request.getHeader("Authorization"))
            assertNull(request.getHeader("Cookie"))
            assertNull(request.getHeader("Origin"))
            server.enqueue(
                MockResponse()
                    .setResponseCode(401)
                    .setBody("""{"error":"Authentication required"}""")
            )
            try {
                api.me()
                fail("Expected revoked session")
            } catch (error: ApiException) {
                assertEquals(401, error.status)
            }
            server.enqueue(
                MockResponse().setResponseCode(302).setHeader("Location", "https://example.test/")
            )
            try {
                api.occurrences(OccurrenceView.TODAY)
                fail("Must not follow redirects")
            } catch (error: ApiException) {
                assertEquals(302, error.status)
            }
        }
    }

    @Test
    fun previewAndConfirmedDefinitionUseExactContractShapes() = runTest {
        MockWebServer().use { server ->
            server.enqueue(
                MockResponse()
                    .setBody(
                        """{"title":"Water plants","due_date":"2027-03-10","recurrence":$RECURRENCE_JSON,"timezone":"Europe/Istanbul","today":"2027-03-10","warnings":["due_date_defaulted_to_today"],"dates":[{"date":"2027-03-10","conditional":false},{"date":"2027-03-12","conditional":true}],"tags":["home","garden"]}"""
                    )
            )
            val created =
                """{"definition":{"id":"def-1"},"occurrence":${occurrenceJson("occ-1", "pending")}}"""
            server.enqueue(MockResponse().setResponseCode(201).setBody(created))
            server.enqueue(MockResponse().setResponseCode(201).setBody(created))
            val api = testApi(server)
            val preview = api.preview("Water plants every! 2 days #home #garden")
            assertEquals(listOf("home", "garden"), preview.tags)
            assertEquals("Every! 2 days (after completion)", preview.recurrence?.label())
            assertEquals(listOf(false, true), preview.dates.map { it.conditional })
            assertEquals(listOf("due_date_defaulted_to_today"), preview.warnings)
            val previewRequest = server.takeRequest()
            assertEquals("POST", previewRequest.method)
            assertEquals("/api/v1/task-previews", previewRequest.path)
            assertEquals(
                json("""{"text":"Water plants every! 2 days #home #garden"}"""),
                json(previewRequest.body.readUtf8()),
            )
            val key = "5f0c6a8e-9b1d-4c2e-8f3a-7d6b5e4c3a21"
            assertEquals("occ-1", api.createDefinition(preview, key).occurrence.id)
            val request = server.takeRequest()
            assertEquals("POST", request.method)
            assertEquals("/api/v1/task-definitions", request.path)
            assertEquals(key, request.getHeader("Idempotency-Key"))
            assertEquals("Bearer test-native-credential", request.getHeader("Authorization"))
            assertEquals(
                json(
                    """{"title":"Water plants","due_date":"2027-03-10","timezone":"Europe/Istanbul","recurrence":$RECURRENCE_JSON,"tags":["home","garden"]}"""
                ),
                json(request.body.readUtf8()),
            )
            api.createDefinition(preview.copy(recurrence = null, tags = emptyList()), key)
            assertEquals(
                json(
                    """{"title":"Water plants","due_date":"2027-03-10","timezone":"Europe/Istanbul","recurrence":null,"tags":[]}"""
                ),
                json(server.takeRequest().body.readUtf8()),
            )
        }
    }

    @Test
    fun occurrenceViewsQueryByNameAndErrorsExposeStableCodes() = runTest {
        MockWebServer().use { server ->
            val completed =
                occurrenceJson("occ-1", "completed", "\"2027-03-10T13:00:00.000Z\"", """["home"]""")
            val missed = occurrenceJson("occ-2", "not_done")
            server.enqueue(
                MockResponse()
                    .setBody(
                        """{"items":[$completed,$missed],"today":"2027-03-10","timezone":"Europe/Istanbul","as_of":"2027-03-10T12:00:00.000Z"}"""
                    )
            )
            server.enqueue(
                MockResponse()
                    .setResponseCode(409)
                    .setBody(
                        """{"error":"Confirm your timezone first.","code":"timezone_required"}"""
                    )
            )
            server.enqueue(
                MockResponse()
                    .setResponseCode(503)
                    .setHeader("Retry-After", "1")
                    .setBody(
                        """{"error":"Catching up. Please retry.","code":"schedule_catch_up"}"""
                    )
            )
            server.enqueue(MockResponse().setResponseCode(500).setBody("not json"))
            val api = testApi(server)
            val history = api.occurrences(OccurrenceView.HISTORY)
            assertEquals("/api/v1/occurrences?view=history", server.takeRequest().path)
            assertEquals(
                listOf(OccurrenceStatus.COMPLETED, OccurrenceStatus.NOT_DONE),
                history.items.map { it.status },
            )
            assertEquals("2027-03-10T13:00:00.000Z", history.items[0].completedAt)
            assertNull(history.items[1].completedAt)
            assertEquals(listOf("home"), history.items[0].tags)
            assertEquals(emptyList<String>(), history.items[1].tags)
            assertEquals("2027-03-10", history.today)
            val required = apiError { api.preview("Water plants") }
            assertEquals(409, required.status)
            assertEquals("timezone_required", required.code)
            assertEquals("Confirm your timezone first.", required.message)
            val catchUp = apiError { api.occurrences(OccurrenceView.TODAY) }
            assertEquals(503, catchUp.status)
            assertEquals("schedule_catch_up", catchUp.code)
            val unknown = apiError { api.occurrences(OccurrenceView.TODAY) }
            assertNull(unknown.code)
            assertEquals("Request failed (500). Please retry.", unknown.message)
        }
    }

    @Test
    fun recurrenceLabelsDistinguishFixedAndAfterCompletion() {
        assertEquals(
            "Every day",
            Recurrence(RecurrenceMode.FIXED, Interval(1, IntervalUnit.DAY)).label(),
        )
        assertEquals(
            "Every 3 weeks",
            Recurrence(RecurrenceMode.FIXED, Interval(3, IntervalUnit.WEEK)).label(),
        )
        assertEquals(
            "Every! 2 months (after completion)",
            Recurrence(RecurrenceMode.AFTER_COMPLETION, Interval(2, IntervalUnit.MONTH)).label(),
        )
    }

    @Test
    fun confirmRetriesReuseIdempotencyKeyAndEditsInvalidatePreview() = runTest {
        val api = FakeApi()
        val store = MemoryStore("stored-test-credential")
        val factory: (String) -> OutpostApi = { api }
        val controller = AppController(this, store, false, "https://t.test", factory)
        controller.restore().join()
        controller.entry("Water plants every! 2 days")
        controller.preview().join()
        assertEquals("Water plants", controller.state.value.preview?.title)
        controller.confirm().join()
        assertEquals("Busy. Please retry.", controller.state.value.error)
        assertNotNull(controller.state.value.preview)
        controller.confirm().join()
        assertNull(controller.state.value.error)
        assertNull(controller.state.value.preview)
        assertEquals("", controller.state.value.entry)
        assertEquals("Task added.", controller.state.value.notice)
        assertEquals(listOf(api.keys[0], api.keys[0]), api.keys)
        controller.entry("Feed cat every day")
        controller.preview().join()
        assertNotNull(controller.state.value.preview)
        controller.entry("Feed cat every 2 days")
        assertNull(controller.state.value.preview)
        controller.preview().join()
        controller.confirm().join()
        assertEquals(3, api.keys.size)
        assertNotEquals(api.keys[0], api.keys[2])
        controller.complete("occ-1").join()
        assertEquals("Next: 2027-03-12", controller.state.value.notice)
        api.createErrors += ApiException(409, "Preview again.", "timezone_changed")
        controller.entry("Pay bill today")
        controller.preview().join()
        controller.confirm().join()
        assertEquals("Preview again.", controller.state.value.error)
        assertNull(controller.state.value.preview)
        assertEquals("Pay bill today", controller.state.value.entry)
        controller.preview().join()
        controller.confirm().join()
        assertNull(controller.state.value.error)
        assertEquals(5, api.keys.size)
        assertNotEquals(api.keys[3], api.keys[4])
    }

    @Test
    fun tagFilterIsEncodedAndTagListParses() = runTest {
        MockWebServer().use { server ->
            val list =
                """{"items":[],"today":"2027-03-10","timezone":"Europe/Istanbul","as_of":"2027-03-10T12:00:00.000Z"}"""
            server.enqueue(MockResponse().setBody(list))
            server.enqueue(MockResponse().setBody(list))
            server.enqueue(
                MockResponse()
                    .setBody(
                        """{"items":[{"name":"garden","pending":0},{"name":"home","pending":2}]}"""
                    )
            )
            val api = testApi(server)
            api.occurrences(OccurrenceView.UPCOMING, "home")
            assertEquals("/api/v1/occurrences?view=upcoming&tag=home", server.takeRequest().path)
            api.occurrences(OccurrenceView.HISTORY, "café&x")
            assertEquals(
                "/api/v1/occurrences?view=history&tag=caf%C3%A9%26x",
                server.takeRequest().path,
            )
            assertEquals(listOf(TagSummary("garden", 0), TagSummary("home", 2)), api.tags())
            val request = server.takeRequest()
            assertEquals("GET", request.method)
            assertEquals("/api/v1/tags", request.path)
        }
    }

    @Test
    fun tagFilterIsSharedAcrossTabsAndClearsOnSignOut() = runTest {
        val api = FakeApi()
        api.createErrors.clear()
        val store = MemoryStore("stored-test-credential")
        val controller = AppController(this, store, false, "https://t.test") { api }
        controller.restore().join()
        assertEquals(Tab.TODAY, controller.state.value.tab)
        assertEquals(listOf(TagSummary("home", 1)), controller.state.value.tags)
        assertTrue(api.queries.all { it.second == null })
        controller.entry("Water plants #Home")
        controller.preview().join()
        assertEquals(listOf("home"), controller.state.value.preview?.tags)
        controller.confirm().join()
        assertEquals(listOf("home"), api.created.single().tags)
        api.queries.clear()
        controller.tag("home").join()
        assertEquals("home", controller.state.value.tagFilter)
        assertEquals(OccurrenceView.entries.map { it to "home" }, api.queries)
        controller.tab(Tab.UPCOMING)
        controller.tab(Tab.HISTORY)
        assertEquals("home", controller.state.value.tagFilter)
        controller.tag("garden").join()
        assertTrue(controller.state.value.today.isEmpty())
        controller.tag(null).join()
        assertNull(controller.state.value.tagFilter)
        assertEquals(1, controller.state.value.today.size)
        controller.tab(Tab.TODAY)
        controller.openTag("home").join()
        assertEquals(Tab.TAGS, controller.state.value.tab)
        assertEquals("home", controller.state.value.tagFilter)
        assertEquals("occ-1", controller.state.value.today.single().id)
        controller.logout().join()
        assertNull(controller.state.value.user)
        assertNull(controller.state.value.tagFilter)
        assertEquals(Tab.TODAY, controller.state.value.tab)
        assertTrue(controller.state.value.tags.isEmpty())
    }
}
