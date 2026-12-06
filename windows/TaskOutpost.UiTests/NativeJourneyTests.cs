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

    private static void InvokeName(Window window, string name)
    {
        AutomationElement? button = null;
        Wait(() => (button = window.FindFirstDescendant(cf => cf.ByName(name))) is { IsEnabled: true }, $"Missing enabled app action {name}");
        button!.Patterns.Invoke.Pattern.Invoke();
    }

    private static bool HasText(AutomationElement parent, string text) =>
        parent.FindAllDescendants().Any(element => element.Properties.Name.ValueOrDefault?.Contains(text, StringComparison.Ordinal) == true);

    private static void Tab(Window window, string id) => Find(window, id).Patterns.SelectionItem.Pattern.Select();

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
            Find(window, "TaskText").AsTextBox().Text = "Water plants every! 2 days";
            Invoke(window, "PreviewTask");
            Wait(() => Find(window, "PreviewTitle").Name == "Title: Water plants", "Preview title was not shown");
            Assert.StartsWith($"Due: {today:yyyy-MM-dd}", Find(window, "PreviewDue").Name, StringComparison.Ordinal);
            Assert.Equal("Every! 2 days (after completion)", Find(window, "PreviewRecurrence").Name);
            Invoke(window, "ConfirmTask");
            Wait(() => HasText(Find(window, "TodayList"), "Water plants"), "Confirmed task did not appear in Today");
            InvokeName(window, "Complete Water plants");
            Wait(() => HasText(Find(window, "Message"), $"Next: {next}"), "Next due date feedback was not shown");
            Wait(() => HasText(Find(window, "HistoryList"), "Water plants") && HasText(Find(window, "HistoryList"), "Completed: "),
                "Completed occurrence did not appear in History");
            Wait(() => HasText(Find(window, "UpcomingList"), $"Due: {next}"), "Next occurrence did not appear in Upcoming");
            Tab(window, "ProfileTab");
            Find(window, "DisplayName").AsTextBox().Text = "Windows Admin";
            Invoke(window, "SaveProfile");
            Wait(() => Find(window, "Identity").Name.Contains("Windows Admin", StringComparison.Ordinal), "Profile was not saved");
            application.Close();
            application.Dispose();
            application = Application.Launch(new ProcessStartInfo(executable) { Arguments = $"--profile \"{profile}\"" });
            window = application.GetMainWindow(automation, TimeSpan.FromSeconds(30));
            Assert.NotNull(window);
            Wait(() => Find(window, "Identity").Name.Contains("Windows Admin", StringComparison.Ordinal), "Stored credential did not restore sign-in");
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
