package org.taskoutpost.app

import java.net.URI
import java.net.URLEncoder
import java.security.MessageDigest
import java.security.SecureRandom
import java.util.Base64
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody

@Serializable
enum class Role {
    @SerialName("admin") ADMIN,
    @SerialName("member") MEMBER,
}

@Serializable
enum class AccountStatus {
    @SerialName("pending") PENDING,
    @SerialName("active") ACTIVE,
    @SerialName("disabled") DISABLED,
}

@Serializable
data class User(
    val id: String,
    @SerialName("display_name") val displayName: String,
    val email: String,
    val role: Role,
    val status: AccountStatus,
    @SerialName("created_at") val createdAt: String,
    val timezone: String? = null,
)

@Serializable
enum class RecurrenceMode {
    @SerialName("fixed") FIXED,
    @SerialName("after_completion") AFTER_COMPLETION,
}

@Serializable
enum class IntervalUnit {
    @SerialName("day") DAY,
    @SerialName("week") WEEK,
    @SerialName("month") MONTH,
    @SerialName("year") YEAR,
}

@Serializable data class Interval(val count: Int, val unit: IntervalUnit)

@Serializable data class Recurrence(val mode: RecurrenceMode, val interval: Interval)

fun Recurrence.label(): String {
    val unit = interval.unit.name.lowercase()
    val every = if (interval.count == 1) unit else "${interval.count} ${unit}s"
    return when (mode) {
        RecurrenceMode.FIXED -> "Every $every"
        RecurrenceMode.AFTER_COMPLETION -> "Every! $every (after completion)"
    }
}

@Serializable
enum class OccurrenceStatus {
    @SerialName("pending") PENDING,
    @SerialName("completed") COMPLETED,
    @SerialName("not_done") NOT_DONE,
    @SerialName("cancelled") CANCELLED,
}

@Serializable
data class Occurrence(
    val id: String,
    @SerialName("definition_id") val definitionId: String,
    @SerialName("revision_id") val revisionId: String,
    val title: String,
    @SerialName("due_date") val dueDate: String? = null,
    val status: OccurrenceStatus,
    @SerialName("created_at") val createdAt: String,
    @SerialName("completed_at") val completedAt: String? = null,
    @SerialName("closed_at") val closedAt: String? = null,
    @SerialName("closure_reason") val closureReason: String? = null,
    val recurrence: Recurrence? = null,
    val tags: List<String> = emptyList(),
)

@Serializable data class PreviewDate(val date: String, val conditional: Boolean)

@Serializable
data class TaskPreview(
    val title: String,
    @SerialName("due_date") val dueDate: String,
    val recurrence: Recurrence? = null,
    val timezone: String,
    val today: String,
    val warnings: List<String> = emptyList(),
    val dates: List<PreviewDate> = emptyList(),
    val tags: List<String> = emptyList(),
)

@Serializable
data class NewDefinition(
    val title: String,
    @SerialName("due_date") val dueDate: String,
    val timezone: String,
    val recurrence: Recurrence?,
    val tags: List<String>,
)

@Serializable data class TagSummary(val name: String, val pending: Int)

@Serializable data class TagList(val items: List<TagSummary>)

@Serializable data class Created(val occurrence: Occurrence)

@Serializable
data class Completion(
    val occurrence: Occurrence,
    @SerialName("next_occurrence") val nextOccurrence: Occurrence? = null,
    @SerialName("next_due_date") val nextDueDate: String? = null,
)

@Serializable
data class OccurrenceList(
    val items: List<Occurrence>,
    val today: String? = null,
    val timezone: String? = null,
    @SerialName("as_of") val asOf: String,
)

enum class OccurrenceView(val query: String) {
    OVERDUE("overdue"),
    TODAY("today"),
    UPCOMING("upcoming"),
    UNDATED("undated"),
    HISTORY("history"),
}

@Serializable private data class ErrorBody(val error: String? = null, val code: String? = null)

@Serializable data class Me(val user: User)

@Serializable
data class NativeStart(
    @SerialName("request_id") val requestId: String,
    @SerialName("verification_uri") val verificationUri: String,
    @SerialName("verification_code") val verificationCode: String,
    @SerialName("expires_in") val expiresIn: Int,
    val interval: Int,
)

@Serializable
data class Credential(val token: String, @SerialName("expires_at") val expiresAt: Long)

class ApiException(val status: Int, message: String, val code: String? = null) : Exception(message)

object ServerAddress {
    fun parse(input: String, allowLoopback: Boolean): String {
        val uri = URI(input.trim())
        val host = uri.host?.lowercase()?.removeSurrounding("[", "]")
        val local = host in setOf("127.0.0.1", "localhost", "::1")
        require(
            host != null &&
                (uri.scheme == "https" || (allowLoopback && local && uri.scheme == "http")) &&
                uri.rawUserInfo == null &&
                uri.rawQuery == null &&
                uri.rawFragment == null &&
                uri.rawPath in listOf("", "/") &&
                (uri.port == -1 || uri.port in 1..65535)
        ) {
            "Enter an HTTPS server origin, without a path. Debug builds also allow HTTP loopback."
        }
        return uri.toASCIIString().trimEnd('/')
    }

    fun verifyBrowserUrl(server: String, url: String): String {
        val target = URI(url)
        val expected = URI(server)
        require(
            target.scheme == expected.scheme &&
                target.rawAuthority == expected.rawAuthority &&
                target.rawPath.startsWith("/auth/native/") &&
                target.rawQuery == null &&
                target.rawFragment == null &&
                target.rawUserInfo == null
        ) {
            "The server returned an invalid sign-in address."
        }
        return url
    }
}

object Pkce {
    fun verifier(): String {
        val bytes = ByteArray(32)
        SecureRandom().nextBytes(bytes)
        return Base64.getUrlEncoder().withoutPadding().encodeToString(bytes)
    }

    fun challenge(verifier: String): String =
        Base64.getUrlEncoder()
            .withoutPadding()
            .encodeToString(
                MessageDigest.getInstance("SHA-256").digest(verifier.toByteArray(Charsets.US_ASCII))
            )
}

interface OutpostApi {
    var token: String?

    suspend fun start(challenge: String): NativeStart

    suspend fun redeem(id: String, verifier: String): Credential?

    suspend fun me(): User

    suspend fun updateTimezone(timezone: String): User

    suspend fun preview(text: String): TaskPreview

    suspend fun createDefinition(preview: TaskPreview, idempotencyKey: String): Created

    suspend fun occurrences(view: OccurrenceView, tag: String? = null): OccurrenceList

    suspend fun tags(): List<TagSummary>

    suspend fun complete(id: String): Completion

    suspend fun profile(name: String): User

    suspend fun users(): List<User>

    suspend fun updateUser(id: String, role: Role, status: AccountStatus): User

    suspend fun logout()
}

class HttpOutpostApi(private val server: String) : OutpostApi {
    override var token: String? = null
    private val json = Json { ignoreUnknownKeys = true }
    private val client =
        OkHttpClient.Builder()
            .followRedirects(false)
            .followSslRedirects(false)
            .connectTimeout(15, TimeUnit.SECONDS)
            .readTimeout(15, TimeUnit.SECONDS)
            .callTimeout(20, TimeUnit.SECONDS)
            .build()

    private suspend fun call(
        method: String,
        path: String,
        payload: String? = null,
        headers: Map<String, String> = emptyMap(),
    ): String? =
        withContext(Dispatchers.IO) {
            val body =
                if (method == "GET") null
                else (payload ?: "{}").toRequestBody("application/json".toMediaType())
            val request = Request.Builder().url(server + path).method(method, body)
            token?.let { request.header("Authorization", "Bearer $it") }
            headers.forEach { (name, value) -> request.header(name, value) }
            client.newCall(request.build()).execute().use { response ->
                val text = response.body?.string().orEmpty()
                if (!response.isSuccessful) {
                    val error = runCatching { json.decodeFromString<ErrorBody>(text) }.getOrNull()
                    throw ApiException(
                        response.code,
                        error?.error ?: "Request failed (${response.code}). Please retry.",
                        error?.code,
                    )
                }
                if (response.code == 202 || response.code == 204) null else text
            }
        }

    private fun payload(vararg values: Pair<String, String>): String =
        buildJsonObject { values.forEach { (key, value) -> put(key, value) } }.toString()

    override suspend fun start(challenge: String): NativeStart =
        json.decodeFromString(
            call(
                "POST",
                "/api/v1/native/start",
                payload("platform" to "android", "code_challenge" to challenge),
            )!!
        )

    override suspend fun redeem(id: String, verifier: String): Credential? =
        call(
                "POST",
                "/api/v1/native/token",
                payload("request_id" to id, "code_verifier" to verifier),
            )
            ?.let { json.decodeFromString(it) }

    override suspend fun me(): User = json.decodeFromString<Me>(call("GET", "/api/v1/me")!!).user

    override suspend fun updateTimezone(timezone: String): User =
        json.decodeFromString(call("PATCH", "/api/v1/me", payload("timezone" to timezone))!!)

    override suspend fun preview(text: String): TaskPreview =
        json.decodeFromString(call("POST", "/api/v1/task-previews", payload("text" to text))!!)

    override suspend fun createDefinition(preview: TaskPreview, idempotencyKey: String): Created =
        json.decodeFromString(
            call(
                "POST",
                "/api/v1/task-definitions",
                json.encodeToString(
                    NewDefinition(
                        preview.title,
                        preview.dueDate,
                        preview.timezone,
                        preview.recurrence,
                        preview.tags,
                    )
                ),
                mapOf("Idempotency-Key" to idempotencyKey),
            )!!
        )

    override suspend fun occurrences(view: OccurrenceView, tag: String?): OccurrenceList {
        val filter = tag?.let { "&tag=" + URLEncoder.encode(it, "UTF-8") }.orEmpty()
        return json.decodeFromString(call("GET", "/api/v1/occurrences?view=${view.query}$filter")!!)
    }

    override suspend fun tags(): List<TagSummary> =
        json.decodeFromString<TagList>(call("GET", "/api/v1/tags")!!).items

    override suspend fun complete(id: String): Completion =
        json.decodeFromString(call("POST", "/api/v1/occurrences/$id/complete")!!)

    override suspend fun profile(name: String): User =
        json.decodeFromString(call("PATCH", "/api/v1/me", payload("display_name" to name))!!)

    override suspend fun users(): List<User> = json.decodeFromString(call("GET", "/api/v1/users")!!)

    override suspend fun updateUser(id: String, role: Role, status: AccountStatus): User =
        json.decodeFromString(
            call(
                "PATCH",
                "/api/v1/users/$id",
                """{"role":${json.encodeToString(role)},"status":${json.encodeToString(status)}}""",
            )!!
        )

    override suspend fun logout() {
        call("POST", "/auth/logout")
    }
}
