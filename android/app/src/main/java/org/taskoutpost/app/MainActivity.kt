package org.taskoutpost.app

import android.app.Application
import android.net.Uri
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.browser.customtabs.CustomTabsIntent
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewModelScope
import androidx.lifecycle.viewmodel.compose.viewModel
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle

class OutpostViewModel(application: Application) : AndroidViewModel(application) {
    private val credentials = SecureCredentials(application)
    val controller =
        AppController(viewModelScope, credentials, BuildConfig.DEBUG, credentials.server)

    init {
        controller.restore()
    }
}

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        setContent {
            val model: OutpostViewModel = viewModel()
            OutpostContent(model.controller) { url ->
                CustomTabsIntent.Builder().build().launchUrl(this, Uri.parse(url))
            }
        }
    }
}

private fun localTime(value: String): String =
    runCatching {
            DateTimeFormatter.ofLocalizedDateTime(FormatStyle.MEDIUM)
                .withZone(ZoneId.systemDefault())
                .format(Instant.parse(value))
        }
        .getOrDefault(value)

@Composable
fun OutpostContent(controller: AppController, openBrowser: (String) -> Unit) {
    val state by controller.state.collectAsStateWithLifecycle()
    MaterialTheme {
        Scaffold(
            bottomBar = {
                if (state.user != null) {
                    NavigationBar {
                        Tab.entries
                            .filter { it != Tab.USERS || state.user?.role == Role.ADMIN }
                            .forEach { tab ->
                                val label = tab.name.lowercase().replaceFirstChar { it.uppercase() }
                                NavigationBarItem(
                                    selected = state.tab == tab,
                                    onClick = { controller.tab(tab) },
                                    icon = { Text(label.take(1)) },
                                    label = { Text(label) },
                                    enabled = !state.busy,
                                )
                            }
                    }
                }
            }
        ) { padding ->
            Column(
                Modifier.fillMaxSize().padding(padding).padding(horizontal = 16.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                Text("Task Outpost", style = MaterialTheme.typography.headlineLarge)
                if (state.busy) LinearProgressIndicator(Modifier.fillMaxWidth())
                state.error?.let {
                    Text(
                        it,
                        color = MaterialTheme.colorScheme.error,
                        modifier = Modifier.semantics { liveRegion = LiveRegionMode.Assertive },
                    )
                    if (state.user != null) {
                        TextButton(onClick = { controller.refresh() }, enabled = !state.busy) {
                            Text("Retry")
                        }
                    }
                }
                state.notice?.let {
                    Text(it, Modifier.semantics { liveRegion = LiveRegionMode.Polite })
                }
                val user = state.user
                if (user == null) {
                    OutlinedTextField(
                        value = state.server,
                        onValueChange = controller::server,
                        label = { Text("Server address") },
                        placeholder = { Text("https://tasks.example.org") },
                        modifier = Modifier.fillMaxWidth(),
                        singleLine = true,
                        enabled = !state.busy,
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri),
                    )
                    Text(
                        "Sign in in your browser. New installations ask for the bootstrap secret there."
                    )
                    if (state.verificationCode != null) {
                        Text("Compare code: ${state.verificationCode}")
                        Text("Approve in your browser, then return here. Waiting for approval...")
                        Button(onClick = controller::cancelSignIn) { Text("Cancel sign-in") }
                    } else {
                        Button(
                            onClick = { controller.connect(openBrowser) },
                            enabled = !state.busy && state.server.isNotBlank(),
                        ) {
                            Text("Sign in")
                        }
                    }
                } else {
                    Text("Signed in as ${user.displayName}")
                    Row {
                        TextButton(onClick = { controller.refresh() }, enabled = !state.busy) {
                            Text("Refresh")
                        }
                        TextButton(onClick = { controller.logout() }, enabled = !state.busy) {
                            Text("Sign out")
                        }
                    }
                    when (state.tab) {
                        Tab.TASKS -> Tasks(state, controller)
                        Tab.PROFILE -> Profile(state, controller)
                        Tab.USERS -> Users(state, controller)
                    }
                }
            }
        }
    }
}

@Composable
private fun Tasks(state: ScreenState, controller: AppController) {
    val focusManager = LocalFocusManager.current
    val listState = rememberLazyListState()
    val canPreview = !state.busy && state.entry.isNotBlank()
    // Hide the keyboard so the preview card below the entry field is visible.
    val showPreview = {
        focusManager.clearFocus()
        controller.preview()
    }
    LaunchedEffect(state.preview) { if (state.preview != null) listState.scrollToItem(0) }
    if (state.user?.timezone == null) {
        Text("Confirm your timezone", style = MaterialTheme.typography.titleLarge)
        Text("Today and due dates use your timezone. Check the suggestion from this device.")
        TimezoneSetting(state, controller, "Confirm timezone")
    } else {
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            OutlinedTextField(
                value = state.entry,
                onValueChange = controller::entry,
                label = { Text("What needs doing?") },
                modifier = Modifier.weight(1f),
                enabled = !state.busy,
                singleLine = true,
                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
                keyboardActions = KeyboardActions(onDone = { if (canPreview) showPreview() }),
            )
            Button(enabled = canPreview, onClick = { showPreview() }) { Text("Preview") }
        }
        Text("Add a date or repeat: tomorrow, 2027-04-01, every 2 weeks, every! 3 days.")
        state.todayDate?.let { Text("Today is $it in ${state.user?.timezone}.") }
    }
    LazyColumn(
        state = listState,
        modifier = Modifier.testTag("tasks-list"),
        contentPadding = PaddingValues(bottom = 16.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        state.preview?.let { preview ->
            item(key = "preview") { PreviewCard(preview, state.busy, controller) }
        }
        val complete: (String) -> Unit = { controller.complete(it) }
        section("Overdue", state.overdue, "Nothing overdue.", state.busy, complete)
        section("Today", state.today, "Nothing due today.", state.busy, complete)
        section("Upcoming", state.upcoming, "Nothing upcoming.", state.busy, null)
        if (state.undated.isNotEmpty()) {
            section("Undated", state.undated, "", state.busy, complete)
        }
        section("History", state.history, "Finished tasks will appear here.", state.busy, null)
    }
}

private fun LazyListScope.section(
    title: String,
    occurrences: List<Occurrence>,
    empty: String,
    busy: Boolean,
    complete: ((String) -> Unit)?,
) {
    item(key = "$title-heading") { Text(title, style = MaterialTheme.typography.titleLarge) }
    if (occurrences.isEmpty()) item(key = "$title-empty") { Text(empty) }
    items(occurrences, key = { "$title-${it.id}" }) { occurrence ->
        OccurrenceCard(occurrence, busy, complete?.let { action -> { action(occurrence.id) } })
    }
}

private fun PreviewDate.label(): String = if (conditional) "$date (if done on time)" else date

@Composable
private fun PreviewCard(preview: TaskPreview, busy: Boolean, controller: AppController) {
    Card(Modifier.fillMaxWidth()) {
        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Text("Check before adding", style = MaterialTheme.typography.titleMedium)
            Text(preview.title, style = MaterialTheme.typography.titleLarge)
            Text("Due: ${preview.dueDate}")
            if ("due_date_defaulted_to_today" in preview.warnings) {
                Text("No date was given, so it is due today.")
            }
            Text(preview.recurrence?.label() ?: "Does not repeat")
            if (preview.dates.isNotEmpty()) {
                Text("Dates: ${preview.dates.joinToString { it.label() }}")
            }
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Button(onClick = { controller.confirm() }, enabled = !busy) { Text("Confirm") }
                TextButton(onClick = controller::cancelPreview, enabled = !busy) { Text("Cancel") }
            }
        }
    }
}

@Composable
private fun OccurrenceCard(occurrence: Occurrence, busy: Boolean, onComplete: (() -> Unit)?) {
    Card(Modifier.fillMaxWidth()) {
        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Text(occurrence.title, style = MaterialTheme.typography.titleMedium)
            occurrence.dueDate?.let { Text("Due: $it") }
            occurrence.recurrence?.let { Text(it.label()) }
            val completed = occurrence.completedAt?.let { localTime(it) } ?: "time unknown"
            when (occurrence.status) {
                OccurrenceStatus.COMPLETED -> Text("Completed: $completed")
                OccurrenceStatus.NOT_DONE ->
                    Text("Not done", color = MaterialTheme.colorScheme.error)
                OccurrenceStatus.CANCELLED -> Text("Cancelled")
                OccurrenceStatus.PENDING -> {}
            }
            if (occurrence.status == OccurrenceStatus.PENDING && onComplete != null) {
                Button(onClick = onComplete, enabled = !busy) {
                    Text("Complete ${occurrence.title}")
                }
            }
        }
    }
}

@Composable
private fun TimezoneSetting(state: ScreenState, controller: AppController, action: String) {
    val current = state.user?.timezone ?: ZoneId.systemDefault().id
    var zone by rememberSaveable(current) { mutableStateOf(current) }
    OutlinedTextField(
        value = zone,
        onValueChange = { zone = it },
        label = { Text("Timezone") },
        enabled = !state.busy,
        modifier = Modifier.fillMaxWidth(),
        singleLine = true,
    )
    Button(onClick = { controller.timezone(zone) }, enabled = !state.busy && zone.isNotBlank()) {
        Text(action)
    }
}

@Composable
private fun Profile(state: ScreenState, controller: AppController) {
    val user = checkNotNull(state.user)
    var name by rememberSaveable(user.displayName) { mutableStateOf(user.displayName) }
    Text("Profile", style = MaterialTheme.typography.titleLarge)
    OutlinedTextField(
        value = name,
        onValueChange = { name = it },
        label = { Text("Display name") },
        enabled = !state.busy,
        modifier = Modifier.fillMaxWidth(),
        singleLine = true,
    )
    Text("Email: ${user.email}")
    Text("Email is managed by your identity provider.")
    Button(onClick = { controller.profile(name) }, enabled = !state.busy && name.isNotBlank()) {
        Text("Save profile")
    }
    Text("Your timezone: ${user.timezone ?: "not confirmed"}")
    TimezoneSetting(state, controller, "Save timezone")
}

@Composable
private fun Users(state: ScreenState, controller: AppController) {
    Text("Users", style = MaterialTheme.typography.titleLarge)
    LazyColumn(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        items(state.users, key = { it.id }) { user ->
            Card(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(12.dp)) {
                    Text(user.displayName, style = MaterialTheme.typography.titleMedium)
                    Text(user.email)
                    Text("${user.role.name.lowercase()} / ${user.status.name.lowercase()}")
                    Row {
                        if (user.status != AccountStatus.ACTIVE) {
                            TextButton(
                                enabled = !state.busy,
                                onClick = {
                                    controller.updateUser(user.id, user.role, AccountStatus.ACTIVE)
                                },
                            ) {
                                Text("Approve ${user.displayName}")
                            }
                        } else {
                            TextButton(
                                enabled = !state.busy,
                                onClick = {
                                    controller.updateUser(
                                        user.id,
                                        user.role,
                                        AccountStatus.DISABLED,
                                    )
                                },
                            ) {
                                Text("Disable ${user.displayName}")
                            }
                        }
                    }
                    TextButton(
                        enabled = !state.busy,
                        onClick = {
                            controller.updateUser(
                                user.id,
                                if (user.role == Role.ADMIN) Role.MEMBER else Role.ADMIN,
                                user.status,
                            )
                        },
                    ) {
                        Text(
                            if (user.role == Role.ADMIN) "Make ${user.displayName} member"
                            else "Make ${user.displayName} admin"
                        )
                    }
                }
            }
        }
    }
}
