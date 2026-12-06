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
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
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
    var title by rememberSaveable { mutableStateOf("") }
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        OutlinedTextField(
            value = title,
            onValueChange = { title = it },
            label = { Text("What needs doing?") },
            modifier = Modifier.weight(1f),
            enabled = !state.busy,
            singleLine = true,
        )
        Button(
            enabled = !state.busy && title.isNotBlank(),
            onClick = {
                controller.add(title).invokeOnCompletion {
                    if (controller.state.value.error == null) title = ""
                }
            },
        ) {
            Text("Add task")
        }
    }
    LazyColumn(
        contentPadding = PaddingValues(bottom = 16.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        item { Text("To do", style = MaterialTheme.typography.titleLarge) }
        if (state.tasks.none { it.completedAt == null }) item { Text("Nothing to do yet.") }
        items(state.tasks.filter { it.completedAt == null }, key = { it.id }) { task ->
            TaskCard(task, state.busy) { controller.complete(task.id) }
        }
        item {
            HorizontalDivider()
            Text("Completed", style = MaterialTheme.typography.titleLarge)
        }
        if (state.tasks.none { it.completedAt != null })
            item { Text("Completed tasks will appear here.") }
        items(state.tasks.filter { it.completedAt != null }, key = { it.id }) { task ->
            TaskCard(task, state.busy) {}
        }
    }
}

@Composable
private fun TaskCard(task: TaskItem, busy: Boolean, complete: () -> Unit) {
    Card(Modifier.fillMaxWidth()) {
        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Text(task.title, style = MaterialTheme.typography.titleMedium)
            Text("Created: ${localTime(task.createdAt)}")
            if (task.completedAt != null) Text("Completed: ${localTime(task.completedAt)}")
            else Button(onClick = complete, enabled = !busy) { Text("Complete ${task.title}") }
        }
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
