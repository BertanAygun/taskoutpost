package org.taskoutpost.app

import java.net.InetAddress
import kotlinx.coroutines.test.runTest
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import org.junit.Assert.*
import org.junit.Test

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
            assertTrue(controller.state.value.tasks.isEmpty())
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
    fun nativeRequestsSendBearerWithoutCookiesAndPreserveTaskTimestamps() = runTest {
        MockWebServer().use { server ->
            server.enqueue(
                MockResponse()
                    .setBody(
                        """{"id":"task","title":"Test","created_at":"2026-01-01T10:00:00.000Z","completed_at":"2026-01-01T11:00:00.000Z"}"""
                    )
            )
            val api =
                HttpOutpostApi(server.url("/").toString().trimEnd('/')).apply {
                    token = "test-native-credential"
                }
            val task = api.complete("task")
            assertEquals("2026-01-01T11:00:00.000Z", task.completedAt)
            val request = server.takeRequest()
            assertEquals("/api/v1/tasks/task/complete", request.path)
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
                api.tasks()
                fail("Must not follow redirects")
            } catch (error: ApiException) {
                assertEquals(302, error.status)
            }
        }
    }
}
