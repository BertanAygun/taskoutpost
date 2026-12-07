using System.Diagnostics;
using System.Globalization;
using System.Net;
using FlaUI.Core;
using FlaUI.Core.AutomationElements;
using FlaUI.UIA3;
using Xunit;

namespace TaskOutpost.UiTests;

public sealed class NativeJourneyTests
{
    private static string Required(string name) =>
        Environment.GetEnvironmentVariable(name) ?? throw new InvalidOperationException("Run through node tests/native/run.mjs windows");

    private static void Wait(Func<bool> ready, string message)
    {
        var end = DateTime.UtcNow.AddSeconds(30);
        while (DateTime.UtcNow < end)
        {
            if (ready()) return;
            Thread.Sleep(100);
        }
        throw new TimeoutException(message);
    }

    private static AutomationElement Find(Window window, string id)
    {
        AutomationElement? element = null;
        Wait(() => (element = window.FindFirstDescendant(cf => cf.ByAutomationId(id))) is not null, $"Missing app element {id}");
        return element!;
    }

    private static void Invoke(Window window, string id)
    {
        var button = Find(window, id);
        Wait(() => button.IsEnabled, $"App element {id} stayed disabled");
        button.Patterns.Invoke.Pattern.Invoke();
    }

    private static void SetText(Window window, string id, string text)
    {
        var box = Find(window, id);
        Wait(() => box.IsEnabled, $"App element {id} stayed disabled");
        box.AsTextBox().Text = text;
    }

    private static void InvokeName(Window window, string name)
    {
        AutomationElement? button = null;
        Wait(() => (button = window.FindFirstDescendant(cf => cf.ByName(name))) is { IsEnabled: true }, $"Missing enabled app action {name}");
        button!.Patterns.Invoke.Pattern.Invoke();
    }

    private static bool HasText(AutomationElement parent, string text) =>
        parent.FindAllDescendants().Any(element => element.Properties.Name.ValueOrDefault?.Contains(text, StringComparison.Ordinal) == true);

    private static bool HasItem(AutomationElement list, params string[] texts) =>
        list.FindAllChildren().Any(item => texts.All(text => HasText(item, text)));

    private static void AddTask(Window window, string text, string title, string recurrence, string list = "TodayList")
    {
        SetText(window, "TaskText", text);
        Invoke(window, "PreviewTask");
        try
        {
            Wait(() => window.FindFirstDescendant(cf => cf.ByAutomationId("PreviewTitle"))?.Name == $"Title: {title}", "");
        }
        catch (TimeoutException)
        {
            var message = window.FindFirstDescendant(cf => cf.ByAutomationId("Message"));
            var shown = message?.FindAllDescendants().Select(element => element.Properties.Name.ValueOrDefault).Where(name => !string.IsNullOrEmpty(name));
            throw new TimeoutException($"Preview for {title} was not shown. Entry: '{Find(window, "TaskText").AsTextBox().Text}', " +
                $"preview: '{window.FindFirstDescendant(cf => cf.ByAutomationId("PreviewTitle"))?.Name}', message: '{string.Join(" | ", shown ?? [])}'");
        }
        Assert.Equal(recurrence, Find(window, "PreviewRecurrence").Name);
        Invoke(window, "ConfirmTask");
        Wait(() => HasText(Find(window, "Message"), $"Added {title}."), $"{title} was not added");
        if (list.Length != 0) Wait(() => HasText(Find(window, list), title), $"{title} did not appear in {list}");
    }

    private static async Task SetClockAsync(HttpClient http, string server, DateOnly date)
    {
        using var content = new StringContent($$"""{"now":"{{date:yyyy-MM-dd}}T12:00:00Z"}""", System.Text.Encoding.UTF8, "application/json");
        using var response = await http.PostAsync($"{server}/test/clock", content);
        Assert.Equal(HttpStatusCode.NoContent, response.StatusCode);
    }

    private static void Tab(Window window, string id)
    {
        var tab = Find(window, id);
        Wait(() => tab.IsEnabled, $"Tab {id} stayed disabled");
        tab.Patterns.SelectionItem.Pattern.Select();
    }

    private static void ChooseTag(Window window, string label)
    {
        var filter = Find(window, "TagFilter");
        Wait(() => filter.IsEnabled, "Tag filter stayed disabled");
        var combo = filter.AsComboBox();
        var detail = "";
        Wait(() =>
        {
            try
            {
                if (combo.ExpandCollapseState != FlaUI.Core.Definitions.ExpandCollapseState.Expanded) combo.Expand();
                var item = combo.FindFirstDescendant(cf => cf.ByName(label));
                detail = $"state {combo.ExpandCollapseState}, item {item?.ControlType} enabled {item?.IsEnabled} offscreen {item?.IsOffscreen}";
                item?.Patterns.SelectionItem.Pattern.Select();
                return item is not null;
            }
            catch (FlaUI.Core.Exceptions.ElementNotEnabledException) { return false; }
        }, $"Tag option {label} could not be selected");
        if (combo.ExpandCollapseState == FlaUI.Core.Definitions.ExpandCollapseState.Expanded) combo.Collapse();
        Wait(() => combo.SelectedItem?.Name == label, $"Tag option {label} was not selected ({detail})");
    }

    [Fact]
    public async Task RealApiApprovalTimezoneRecurringTaskHistoryRestartProfileAdminAndLogout()
    {
        using var automation = new UIA3Automation();
        var executable = Required("TASKOUTPOST_TEST_APP");
        var profile = Required("TASKOUTPOST_TEST_PROFILE");
        var server = Required("TASKOUTPOST_TEST_SERVER");
        var application = Application.Launch(new ProcessStartInfo(executable) { Arguments = $"--profile \"{profile}\"" });
        var window = application.GetMainWindow(automation, TimeSpan.FromSeconds(30));
        Assert.NotNull(window);
        try
        {
            Find(window, "ServerAddress").AsTextBox().Text = server;
            Invoke(window, "SignIn");
            string? uri = null;
            Wait(() => !string.IsNullOrEmpty(uri = Find(window, "VerificationAddress").AsTextBox().Text), "Native handoff did not start");
            using var http = new HttpClient(new HttpClientHandler { AllowAutoRedirect = false, UseCookies = false });
            using var open = await http.GetAsync(uri);
            Assert.Equal(HttpStatusCode.SeeOther, open.StatusCode);
            var cookie = open.Headers.GetValues("Set-Cookie").Single().Split(';')[0];
            using var approval = new HttpRequestMessage(HttpMethod.Post, $"{server}/api/v1/native/request");
            approval.Headers.Add("Cookie", $"{Required("TASKOUTPOST_TEST_WEB_COOKIE")}; {cookie}");
            approval.Headers.Add("Origin", server);
            approval.Headers.Add("X-CSRF-Token", Required("TASKOUTPOST_TEST_WEB_CSRF"));
            using var approved = await http.SendAsync(approval);
            Assert.Equal(HttpStatusCode.NoContent, approved.StatusCode);
            Wait(() => Find(window, "Identity").Name.Contains("Admin User", StringComparison.Ordinal), "App did not redeem approved sign-in");
            var today = DateOnly.ParseExact(Required("TASKOUTPOST_TEST_TODAY"), "yyyy-MM-dd", CultureInfo.InvariantCulture);
            var next = today.AddDays(2).ToString("yyyy-MM-dd", CultureInfo.InvariantCulture);
            Wait(() => !string.IsNullOrEmpty(Find(window, "TimezoneInput").AsTextBox().Text), "Device timezone was not proposed");
            Invoke(window, "ConfirmTimezone");
            SetText(window, "TaskText", "Water plants every! 2 days");
            Invoke(window, "PreviewTask");
            Wait(() => Find(window, "PreviewTitle").Name == "Title: Water plants", "Preview title was not shown");
            Assert.StartsWith($"Due: {today:yyyy-MM-dd}", Find(window, "PreviewDue").Name, StringComparison.Ordinal);
            Assert.Equal("Every! 2 days (after completion)", Find(window, "PreviewRecurrence").Name);
            Assert.Equal("Tags: None", Find(window, "PreviewTags").Name);
            Invoke(window, "ConfirmTask");
            Wait(() => HasText(Find(window, "TodayList"), "Water plants"), "Confirmed task did not appear in Today");
            InvokeName(window, "Complete Water plants");
            Wait(() => HasText(Find(window, "Message"), $"Next: {next}"), "Next due date feedback was not shown");
            Tab(window, "HistoryTab");
            Wait(() => HasText(Find(window, "HistoryList"), "Water plants") && HasText(Find(window, "HistoryList"), "Completed: "),
                "Completed occurrence did not appear in History");
            Tab(window, "UpcomingTab");
            Wait(() => HasText(Find(window, "UpcomingList"), $"Due: {next}"), "Next occurrence did not appear in Upcoming");
            Tab(window, "TagsTab");
            Wait(() => Find(window, "TagHint").Name.StartsWith("No tags yet.", StringComparison.Ordinal), "Tags tab did not explain how to add a tag");
            Tab(window, "TodayTab");
            AddTask(window, "Take vitamins every 1 day", "Take vitamins", "Every day");
            AddTask(window, "Pay bill today", "Pay bill", "Does not repeat");

            SetText(window, "TaskText", "Feed cat today #Home #pets");
            Invoke(window, "PreviewTask");
            Wait(() => Find(window, "PreviewTitle").Name == "Title: Feed cat", "Tagged preview title was not shown");
            Assert.Equal("Tags: #home #pets", Find(window, "PreviewTags").Name);
            Invoke(window, "ConfirmTask");
            Wait(() => HasItem(Find(window, "TodayList"), "Feed cat", "Show tasks tagged home", "Show tasks tagged pets"), "Tagged task did not show its tags in Today");
            AddTask(window, "Plan trip tomorrow #home", "Plan trip", "Does not repeat", list: "");
            ChooseTag(window, "#home (2)");
            Wait(() => HasText(Find(window, "TodayList"), "Feed cat") && !HasText(Find(window, "TodayList"), "Pay bill"),
                "Today was not filtered by tag");
            Tab(window, "UpcomingTab");
            Wait(() => HasText(Find(window, "UpcomingList"), "Plan trip") && !HasText(Find(window, "UpcomingList"), "Water plants"),
                "Upcoming did not keep the tag filter");
            Tab(window, "HistoryTab");
            Wait(() => Find(window, "TagFilter").AsComboBox().SelectedItem?.Name == "#home (2)" && !HasText(Find(window, "HistoryList"), "Water plants"),
                "History did not keep the tag filter");
            Tab(window, "TagsTab");
            Wait(() => HasText(Find(window, "TodayList"), "Feed cat") && HasText(Find(window, "UpcomingList"), "Plan trip"),
                "Tags tab did not show tasks for the selected tag");
            InvokeName(window, "Complete Feed cat");
            Wait(() => HasText(Find(window, "Message"), "Completed Feed cat."), "Due task could not be completed from the Tags tab");
            ChooseTag(window, "#pets (0)");
            Wait(() => !HasText(Find(window, "UpcomingList"), "Plan trip"), "Tags tab did not switch tags");
            Tab(window, "TodayTab");
            ChooseTag(window, "All tags");
            Wait(() => HasText(Find(window, "TodayList"), "Pay bill"), "All tags did not clear the filter");
            Tab(window, "UpcomingTab");
            InvokeName(window, "Show tasks tagged home");
            Wait(() => Find(window, "TasksHeading").Name == "Tasks by tag" && Find(window, "TagFilter").AsComboBox().SelectedItem?.Name == "#home (1)",
                "A task tag did not open the Tags tab");
            Wait(() => HasText(Find(window, "UpcomingList"), "Plan trip"), "Opened tag did not show its tasks");
            Tab(window, "TodayTab");
            ChooseTag(window, "All tags");

            var tomorrow = today.AddDays(1);
            await SetClockAsync(http, server, tomorrow);
            Invoke(window, "Refresh");
            Wait(() => HasItem(Find(window, "TodayList"), "Take vitamins", $"Due: {tomorrow:yyyy-MM-dd}"), "Next fixed occurrence did not appear in Today");
            Wait(() => HasItem(Find(window, "OverdueList"), "Pay bill", $"Due: {today:yyyy-MM-dd}"), "Unfinished one-off task did not appear in Overdue");
            Tab(window, "HistoryTab");
            Wait(() => HasItem(Find(window, "HistoryList"), "Take vitamins", "Not done", $"Due: {today:yyyy-MM-dd}"),
                "Missed fixed occurrence was not closed as Not done in History");
            Tab(window, "UpcomingTab");
            Wait(() => HasItem(Find(window, "UpcomingList"), "Water plants", $"Due: {next}"), "Completion-based successor moved before its due date");
            await SetClockAsync(http, server, today);
            Tab(window, "TodayTab");
            Invoke(window, "Refresh");
            Wait(() => !HasText(Find(window, "OverdueList"), "Pay bill"), "Clock reset was not reflected");
            Tab(window, "ProfileTab");
            SetText(window, "DisplayName", "Windows Admin");
            Invoke(window, "SaveProfile");
            Wait(() => Find(window, "Identity").Name.Contains("Windows Admin", StringComparison.Ordinal), "Profile was not saved");
            application.Close();
            application.Dispose();
            application = Application.Launch(new ProcessStartInfo(executable) { Arguments = $"--profile \"{profile}\"" });
            window = application.GetMainWindow(automation, TimeSpan.FromSeconds(30));
            Assert.NotNull(window);
            Wait(() => Find(window, "Identity").Name.Contains("Windows Admin", StringComparison.Ordinal), "Stored credential did not restore sign-in");
            Tab(window, "HistoryTab");
            Wait(() => HasText(Find(window, "HistoryList"), "Water plants"), "History did not survive app restart");
            Tab(window, "UsersTab");
            InvokeName(window, "Approve Member User");
            InvokeName(window, "Disable Member User");
            InvokeName(window, "Disable Windows Admin");
            Wait(() => Find(window, "Message").FindFirstDescendant(cf => cf.ByName("The last active admin cannot be removed")) is not null, "Last-admin protection was not surfaced");
            Invoke(window, "SignOut");
            Wait(() => Find(window, "SignIn").IsEnabled, "Sign-out did not return to login");
        }
        finally
        {
            application.Close();
            application.Dispose();
        }
    }
}
