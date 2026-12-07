package org.taskoutpost.app

import java.util.UUID
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull

interface CredentialStore {
    fun read(server: String): String?

    fun write(server: String, token: String)

    fun clear(server: String)

    fun saveServer(server: String)
}

// Create errors after which the preview is stale and the user must preview again.
private val PREVIEW_RESET_CODES =
    setOf("idempotency_conflict", "timezone_changed", "timezone_required", "due_date_in_past")

enum class Tab(val label: String, val mark: String) {
    TODAY("Today", "T"),
    UPCOMING("Upcoming", "U"),
    HISTORY("History", "H"),
    TAGS("Tags", "#"),
    PROFILE("Profile", "P"),
    USERS("Users", "A"),
}

data class ScreenState(
    val server: String = "",
    val user: User? = null,
    val overdue: List<Occurrence> = emptyList(),
    val today: List<Occurrence> = emptyList(),
    val upcoming: List<Occurrence> = emptyList(),
    val undated: List<Occurrence> = emptyList(),
    val history: List<Occurrence> = emptyList(),
    val todayDate: String? = null,
    val entry: String = "",
    val preview: TaskPreview? = null,
    val users: List<User> = emptyList(),
    val tags: List<TagSummary> = emptyList(),
    // Shared by the Today, Upcoming, History, and Tags tabs; null means all tags.
    val tagFilter: String? = null,
    val tab: Tab = Tab.TODAY,
    val busy: Boolean = false,
    val verificationCode: String? = null,
    val error: String? = null,
    val notice: String? = null,
)

class AppController(
    private val scope: CoroutineScope,
    private val credentials: CredentialStore,
    private val allowLoopback: Boolean,
    initialServer: String = "",
    private val apiFactory: (String) -> OutpostApi = ::HttpOutpostApi,
) {
    private val mutable = MutableStateFlow(ScreenState(server = initialServer))
    val state = mutable.asStateFlow()
    private var api: OutpostApi? = null
    private var signIn: Job? = null
    private var operationId = 0
    // Reused when retrying the same confirmed preview so a lost response cannot duplicate it.
    private var idempotencyKey: String? = null

    fun server(value: String) {
        mutable.value = state.value.copy(server = value)
    }

    fun tab(value: Tab) {
        mutable.value = state.value.copy(tab = value, notice = null)
    }

    private fun operation(block: suspend () -> Unit): Job {
        val id = ++operationId
        return scope.launch {
            if (id != operationId) return@launch
            mutable.value = state.value.copy(busy = true, error = null, notice = null)
            try {
                block()
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (error: Exception) {
                if (id != operationId) return@launch
                if (error is ApiException && error.status == 401) {
                    credentials.clear(state.value.server)
                    api?.token = null
                    mutable.value = ScreenState(server = state.value.server, busy = true)
                }
                mutable.value =
                    state.value.copy(error = error.message ?: "Connection failed. Please retry.")
            } finally {
                if (id == operationId) {
                    mutable.value = state.value.copy(busy = false, verificationCode = null)
                }
            }
        }
    }

    private suspend fun awaitCredential(
        client: OutpostApi,
        flow: NativeStart,
        verifier: String,
    ): Credential {
        while (true) {
            delay(flow.interval * 1000L)
            client.redeem(flow.requestId, verifier)?.let {
                return it
            }
        }
    }

    private suspend fun load() {
        val client = checkNotNull(api)
        val user = client.me()
        val tag = state.value.tagFilter
        val lists = OccurrenceView.entries.associateWith { client.occurrences(it, tag) }
        val tags = client.tags()
        val users = if (user.role == Role.ADMIN) client.users() else emptyList()
        fun items(view: OccurrenceView) = lists[view]?.items.orEmpty()
        mutable.value =
            state.value.copy(
                user = user,
                overdue = items(OccurrenceView.OVERDUE),
                today = items(OccurrenceView.TODAY),
                upcoming = items(OccurrenceView.UPCOMING),
                undated = items(OccurrenceView.UNDATED),
                history = items(OccurrenceView.HISTORY),
                todayDate = lists[OccurrenceView.TODAY]?.today,
                users = users,
                tags = tags,
            )
    }

    fun tag(value: String?): Job {
        // Busy immediately so the filter cannot change again before the reload starts.
        mutable.value = state.value.copy(tagFilter = value, busy = true, notice = null)
        return operation { load() }
    }

    fun openTag(name: String): Job {
        mutable.value =
            state.value.copy(tab = Tab.TAGS, tagFilter = name, busy = true, notice = null)
        return operation { load() }
    }

    fun restore(): Job = operation {
        if (state.value.server.isNotBlank()) {
            val server = ServerAddress.parse(state.value.server, allowLoopback)
            mutable.value = state.value.copy(server = server)
            val token = credentials.read(server)
            if (token != null) {
                api = apiFactory(server).also { it.token = token }
                load()
            }
        }
    }

    fun connect(openBrowser: (String) -> Unit): Job {
        signIn?.cancel()
        val job = operation {
            val server = ServerAddress.parse(state.value.server, allowLoopback)
            mutable.value = state.value.copy(server = server)
            credentials.saveServer(server)
            val client = apiFactory(server)
            api = client
            val saved = credentials.read(server)
            if (saved != null) {
                client.token = saved
                load()
            } else {
                val verifier = Pkce.verifier()
                val flow = client.start(Pkce.challenge(verifier))
                require(flow.expiresIn in 1..600 && flow.interval in 2..30) {
                    "Invalid sign-in expiry."
                }
                mutable.value = state.value.copy(verificationCode = flow.verificationCode)
                openBrowser(ServerAddress.verifyBrowserUrl(server, flow.verificationUri))
                val credential =
                    withTimeoutOrNull(flow.expiresIn * 1000L) {
                        awaitCredential(client, flow, verifier)
                    } ?: error("Sign-in expired. Please start again.")
                credentials.write(server, credential.token)
                client.token = credential.token
                load()
            }
        }
        signIn = job
        return job
    }

    fun cancelSignIn() {
        operationId++
        signIn?.cancel()
        mutable.value = state.value.copy(busy = false, verificationCode = null, error = null)
    }

    fun refresh(): Job = operation { load() }

    fun entry(value: String) {
        if (value == state.value.entry) return
        idempotencyKey = null
        mutable.value = state.value.copy(entry = value, preview = null)
    }

    fun preview(): Job = operation {
        val text = state.value.entry.trim()
        val preview = checkNotNull(api).preview(text)
        idempotencyKey = null
        if (state.value.entry.trim() == text) {
            mutable.value = state.value.copy(preview = preview)
        }
    }

    fun cancelPreview() {
        idempotencyKey = null
        mutable.value = state.value.copy(preview = null)
    }

    fun confirm(): Job = operation {
        val preview = checkNotNull(state.value.preview)
        val key = idempotencyKey ?: UUID.randomUUID().toString().also { idempotencyKey = it }
        try {
            checkNotNull(api).createDefinition(preview, key)
        } catch (error: ApiException) {
            if (error.code in PREVIEW_RESET_CODES) cancelPreview()
            throw error
        }
        idempotencyKey = null
        mutable.value = state.value.copy(entry = "", preview = null)
        load()
        mutable.value = state.value.copy(notice = "Task added.")
    }

    fun complete(id: String): Job = operation {
        val result = checkNotNull(api).complete(id)
        load()
        mutable.value =
            state.value.copy(notice = result.nextDueDate?.let { "Next: $it" } ?: "Completed.")
    }

    fun timezone(zone: String): Job = operation {
        checkNotNull(api).updateTimezone(zone.trim())
        cancelPreview()
        load()
        mutable.value = state.value.copy(notice = "Timezone saved.")
    }

    fun profile(name: String): Job = operation {
        checkNotNull(api).profile(name.trim())
        load()
        mutable.value = state.value.copy(notice = "Profile saved.")
    }

    fun updateUser(id: String, role: Role, status: AccountStatus): Job = operation {
        checkNotNull(api).updateUser(id, role, status)
        load()
    }

    fun logout(): Job = operation {
        checkNotNull(api).logout()
        credentials.clear(state.value.server)
        api = null
        mutable.value = ScreenState(server = state.value.server, busy = true)
    }
}
