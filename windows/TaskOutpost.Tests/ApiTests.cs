using System.Net;
using TaskOutpost.Core;
using Xunit;

namespace TaskOutpost.Tests;

public sealed class ApiTests
{
    [Theory]
    [InlineData("http://tasks.example.test")]
    [InlineData("https://user:password@tasks.example.test")]
    [InlineData("https://tasks.example.test/path")]
    [InlineData("https://tasks.example.test?query=1")]
    [InlineData("https://tasks.example.test/#fragment")]
    public void InvalidServerOriginsAreRejected(string address) =>
        Assert.Throws<ArgumentException>(() => ServerAddress.Parse(address));

    [Fact]
    public void HandoffsStayOnTheSelectedServerAndPkceMatchesRfc7636()
    {
        Assert.Equal("http://127.0.0.1:3000/", ServerAddress.Parse("http://127.0.0.1:3000").AbsoluteUri);
        Assert.Equal("E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM",
            Pkce.Challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"));
        Assert.Throws<InvalidOperationException>(() => ServerAddress.ValidateBrowserUri(
            new Uri("https://tasks.example.test"), new Uri("https://evil.example/auth/native/code")));
    }

    private const string OccurrenceJson = """
        {"id":"occ","definition_id":"def","revision_id":"rev","title":"Water plants","due_date":"2027-03-10","status":"completed",
         "created_at":"2027-03-10T12:00:00.000Z","completed_at":"2027-03-10T12:05:00.000Z","closed_at":"2027-03-10T12:05:00.000Z",
         "closure_reason":"completed","recurrence":{"mode":"after_completion","interval":{"count":2,"unit":"day"}},"tags":["garden","home"]}
        """;

    private static Preview SamplePreview => new("Water plants", new DateOnly(2027, 3, 10),
        new Recurrence(RecurrenceMode.AfterCompletion, new RecurrenceInterval(2, IntervalUnit.Day)), "Europe/Istanbul",
        new DateOnly(2027, 3, 10), ["due_date_defaulted_to_today"], [new(new DateOnly(2027, 3, 10), false)], ["garden", "home"]);

    [Fact]
    public async Task NativeCompletionUsesBearerOnlyAndParsesTheNextDueDate()
    {
        using var handler = new ResponseHandler(request =>
        {
            Assert.Equal("/api/v1/occurrences/occ/complete", request.RequestUri!.AbsolutePath);
            Assert.Equal(HttpMethod.Post, request.Method);
            Assert.Equal("Bearer", request.Headers.Authorization?.Scheme);
            Assert.Equal("test-native-credential", request.Headers.Authorization?.Parameter);
            Assert.False(request.Headers.Contains("Cookie"));
            Assert.False(request.Headers.Contains("Origin"));
            return Json($$"""{"occurrence":{{OccurrenceJson}},"next_occurrence":null,"next_due_date":"2027-03-12"}""");
        });
        using var api = new OutpostApi(new Uri("https://tasks.example.test"), handler) { Token = "test-native-credential" };
        var completion = await api.CompleteAsync("occ", CancellationToken.None);
        Assert.Equal(new DateOnly(2027, 3, 12), completion.NextDueDate);
        Assert.Equal(OccurrenceStatus.Completed, completion.Occurrence.Status);
        Assert.Equal(ClosureReason.Completed, completion.Occurrence.ClosureReason);
        Assert.Equal("Every! 2 days (after completion)", completion.Occurrence.RecurrenceLabel);
        Assert.Equal(["#garden", "#home"], completion.Occurrence.TagLinks.Select(link => link.Label));
        Assert.Equal("Show tasks tagged home", completion.Occurrence.TagLinks[1].OpenLabel);
    }

    [Fact]
    public async Task ConfirmedPreviewIsSentExactlyWithItsIdempotencyKey()
    {
        var key = Guid.NewGuid();
        string? body = null;
        using var handler = new ResponseHandler(request =>
        {
            Assert.Equal("/api/v1/task-definitions", request.RequestUri!.AbsolutePath);
            Assert.Equal(key.ToString("D"), Assert.Single(request.Headers.GetValues("Idempotency-Key")));
            body = request.Content!.ReadAsStringAsync().GetAwaiter().GetResult();
            return Json($$"""
                {"definition":{"id":"def","title":"Water plants","created_at":"2027-03-10T12:00:00.000Z","timezone":"Europe/Istanbul",
                 "recurrence":{"mode":"after_completion","interval":{"count":2,"unit":"day"} } },"occurrence":{{OccurrenceJson}} }
                """, HttpStatusCode.Created);
        });
        using var api = new OutpostApi(new Uri("https://tasks.example.test"), handler);
        await api.CreateDefinitionAsync(SamplePreview, key, CancellationToken.None);
        Assert.Equal("""{"title":"Water plants","due_date":"2027-03-10","timezone":"Europe/Istanbul","recurrence":{"mode":"after_completion","interval":{"count":2,"unit":"day"}},"tags":["garden","home"]}""", body);
    }

    [Fact]
    public async Task RetryingAConfirmationReusesTheKeyAndANewPreviewGetsANewOne()
    {
        var keys = new List<string>();
        var fail = true;
        using var handler = new ResponseHandler(request => request.RequestUri!.AbsolutePath switch
        {
            "/api/v1/me" => Json("""{"user":{"id":"u","display_name":"Admin","email":"a@example.test","role":"member","status":"active","created_at":"2027-01-01T00:00:00.000Z","timezone":"Europe/Istanbul"},"csrf_token":"x"}"""),
            "/api/v1/task-previews" => Json("""{"title":"Water plants","due_date":"2027-03-10","recurrence":null,"timezone":"Europe/Istanbul","today":"2027-03-10","warnings":[],"dates":[{"date":"2027-03-10","conditional":false}]}"""),
            "/api/v1/occurrences" => Json("""{"items":[],"today":"2027-03-10","timezone":"Europe/Istanbul","as_of":"2027-03-10T12:00:00.000Z"}"""),
            "/api/v1/tags" => Json("""{"items":[]}"""),
            "/api/v1/task-definitions" => Record(request),
            _ => throw new InvalidOperationException(request.RequestUri.AbsolutePath),
        });
        HttpResponseMessage Record(HttpRequestMessage request)
        {
            keys.Add(request.Headers.GetValues("Idempotency-Key").Single());
            if (fail) { fail = false; return Json("""{"error":"Temporarily unavailable","code":"schedule_catch_up"}""", HttpStatusCode.ServiceUnavailable); }
            return Json($$"""{"definition":{"id":"def","title":"Water plants","created_at":"2027-03-10T12:00:00.000Z","timezone":"Europe/Istanbul","recurrence":null},"occurrence":{{OccurrenceJson}} }""", HttpStatusCode.Created);
        }
        using var controller = new ClientController(new MemoryCredentials(), "https://tasks.example.test", uri => new OutpostApi(uri, handler));
        await controller.RestoreAsync();
        await controller.PreviewAsync("Water plants");
        var created = 0;
        await controller.ConfirmPreviewAsync(() => created++);
        Assert.Equal("Temporarily unavailable", controller.State.Error);
        Assert.Equal("None", controller.State.Preview!.TagsLabel);
        Assert.Equal(0, created);
        await controller.ConfirmPreviewAsync(() => created++);
        Assert.Equal(1, created);
        Assert.Null(controller.State.Preview);
        Assert.Equal("Added Water plants.", controller.State.Notice);
        await controller.PreviewAsync("Water plants");
        fail = true;
        await controller.ConfirmPreviewAsync();
        Assert.Equal(3, keys.Count);
        Assert.Equal(keys[0], keys[1]);
        Assert.NotEqual(keys[1], keys[2]);
    }

    [Theory]
    [InlineData("timezone_changed")]
    [InlineData("timezone_required")]
    [InlineData("idempotency_conflict")]
    [InlineData("due_date_in_past")]
    public async Task ErrorCodesAreParsedAndStalePreviewsAreDroppedWithTheirKey(string code)
    {
        var keys = new List<string>();
        using var handler = new ResponseHandler(request => request.RequestUri!.AbsolutePath switch
        {
            "/api/v1/me" => Json("""{"user":{"id":"u","display_name":"Admin","email":"a@example.test","role":"member","status":"active","created_at":"2027-01-01T00:00:00.000Z","timezone":"Europe/Istanbul"},"csrf_token":"x"}"""),
            "/api/v1/task-previews" => Json("""{"title":"Water plants","due_date":"2027-03-10","recurrence":null,"timezone":"Europe/Istanbul","today":"2027-03-10","warnings":[],"dates":[]}"""),
            "/api/v1/occurrences" => Json("""{"items":[],"today":"2027-03-10","timezone":"Europe/Istanbul","as_of":"2027-03-10T12:00:00.000Z"}"""),
            "/api/v1/tags" => Json("""{"items":[]}"""),
            _ => Reject(request),
        });
        HttpResponseMessage Reject(HttpRequestMessage request)
        {
            keys.Add(request.Headers.GetValues("Idempotency-Key").Single());
            return Json($$"""{"error":"Preview again.","code":"{{code}}"}""", HttpStatusCode.Conflict);
        }
        using var api = new OutpostApi(new Uri("https://tasks.example.test"), handler);
        var error = await Assert.ThrowsAsync<ApiException>(() => api.CreateDefinitionAsync(SamplePreview, Guid.NewGuid(), CancellationToken.None));
        Assert.Equal(HttpStatusCode.Conflict, error.Status);
        Assert.Equal(code, error.Code);
        Assert.Equal("Preview again.", error.Message);

        using var controller = new ClientController(new MemoryCredentials(), "https://tasks.example.test", uri => new OutpostApi(uri, handler));
        await controller.RestoreAsync();
        await controller.PreviewAsync("Water plants");
        await controller.ConfirmPreviewAsync();
        Assert.Null(controller.State.Preview);
        Assert.Equal("Preview again.", controller.State.Error);
        await controller.ConfirmPreviewAsync();
        Assert.Equal("Preview the task before confirming it.", controller.State.Error);
        await controller.PreviewAsync("Water plants");
        await controller.ConfirmPreviewAsync();
        Assert.Equal(3, keys.Count);
        Assert.NotEqual(keys[1], keys[2]);
    }

    [Fact]
    public async Task UndatedAndHistoryLoadWithoutATimezoneAndDatedViewsAfterConfirmation()
    {
        var requested = new List<string>();
        string? timezone = null;
        string? patch = null;
        using var handler = new ResponseHandler(request =>
        {
            if (request.RequestUri!.AbsolutePath == "/api/v1/me" && request.Method == HttpMethod.Patch)
            {
                patch = request.Content!.ReadAsStringAsync().GetAwaiter().GetResult();
                timezone = "America/Los_Angeles";
            }
            var zone = timezone is null ? "null" : $"\"{timezone}\"";
            var user = $$"""{"id":"u","display_name":"Admin","email":"a@example.test","role":"member","status":"active","created_at":"2027-01-01T00:00:00.000Z","timezone":{{zone}}}""";
            if (request.RequestUri.AbsolutePath == "/api/v1/me")
                return Json(request.Method == HttpMethod.Patch ? user : $$"""{"user":{{user}},"csrf_token":"x"}""");
            if (request.RequestUri.AbsolutePath == "/api/v1/tags") return Json("""{"items":[]}""");
            requested.Add(request.RequestUri.Query);
            var items = request.RequestUri.Query switch
            {
                "?view=history" => $"[{OccurrenceJson}]",
                "?view=undated" => $"[{OccurrenceJson.Replace("\"2027-03-10\"", "null").Replace("\"status\":\"completed\"", "\"status\":\"pending\"")}]",
                _ => "[]",
            };
            return Json($$"""{"items":{{items}},"today":"2027-03-10","timezone":"America/Los_Angeles","as_of":"2027-03-10T12:00:00.000Z"}""");
        });
        using var controller = new ClientController(new MemoryCredentials(), "https://tasks.example.test", uri => new OutpostApi(uri, handler));
        await controller.RestoreAsync();
        Assert.Equal(["?view=undated"], requested);
        Assert.Equal("No due date", Assert.Single(controller.State.Occurrences!.Undated).DueLabel);
        Assert.Empty(controller.State.Occurrences.Today);
        requested.Clear();
        await controller.ConfirmTimezoneAsync(" America/Los_Angeles ");
        Assert.Equal("""{"timezone":"America/Los_Angeles"}""", patch);
        Assert.Equal(["?view=overdue", "?view=today", "?view=undated"], requested);
        Assert.Equal(new DateOnly(2027, 3, 10), controller.State.Occurrences!.Date);
        requested.Clear();
        await controller.SelectTabAsync(TaskTab.History);
        Assert.Equal(["?view=history"], requested);
        var history = Assert.Single(controller.State.Occurrences!.History);
        Assert.Equal("Water plants", history.Title);
        Assert.StartsWith("Completed: ", history.StatusLabel);
    }

    [Fact]
    public async Task TagFilterIsSharedByTaskTabsEncodedAndClearedOnSignOut()
    {
        var requested = new List<string>();
        using var handler = new ResponseHandler(request => request.RequestUri!.AbsolutePath switch
        {
            "/api/v1/me" => Json("""{"user":{"id":"u","display_name":"Member","email":"m@example.test","role":"member","status":"active","created_at":"2027-01-01T00:00:00.000Z","timezone":"Europe/Istanbul"},"csrf_token":"x"}"""),
            "/api/v1/tags" => Json("""{"items":[{"name":"çay","pending":0},{"name":"home","pending":2}]}"""),
            "/api/v1/task-previews" => Json("""{"title":"Feed cat","due_date":"2027-03-10","recurrence":null,"timezone":"Europe/Istanbul","today":"2027-03-10","warnings":[],"dates":[],"tags":["home","pets"]}"""),
            "/api/v1/occurrences" => Record(request),
            "/auth/logout" => new HttpResponseMessage(HttpStatusCode.NoContent),
            _ => throw new InvalidOperationException(request.RequestUri.AbsolutePath),
        });
        HttpResponseMessage Record(HttpRequestMessage request)
        {
            requested.Add(request.RequestUri!.Query);
            return Json("""{"items":[],"today":"2027-03-10","timezone":"Europe/Istanbul","as_of":"2027-03-10T12:00:00.000Z"}""");
        }
        using var controller = new ClientController(new MemoryCredentials(), "https://tasks.example.test", uri => new OutpostApi(uri, handler));
        async Task<string[]> Requests(Func<Task> action)
        {
            requested.Clear();
            await action();
            Assert.Null(controller.State.Error);
            return [.. requested];
        }
        await controller.RestoreAsync();
        Assert.Equal(TaskTab.Today, controller.State.Tab);
        Assert.Equal(["All tags", "#çay (0)", "#home (2)"], controller.State.TagOptions.Select(option => option.Label));
        Assert.Null(controller.State.TagHint);
        await controller.PreviewAsync("Feed cat #home #pets");
        Assert.Equal("#home #pets", controller.State.Preview!.TagsLabel);

        Assert.Empty(await Requests(() => controller.SelectTabAsync(TaskTab.Tags)));
        Assert.Equal(["#çay (0)", "#home (2)"], controller.State.TagOptions.Select(option => option.Label));
        Assert.Equal("Choose a tag to see its overdue, today, and upcoming tasks.", controller.State.TagHint);
        Assert.Equal(["?view=overdue&tag=%C3%A7ay", "?view=today&tag=%C3%A7ay", "?view=upcoming&tag=%C3%A7ay"],
            await Requests(() => controller.SelectTagAsync("çay")));
        Assert.Null(controller.State.TagHint);
        Assert.Equal(["?view=upcoming&tag=%C3%A7ay"], await Requests(() => controller.SelectTabAsync(TaskTab.Upcoming)));
        Assert.Equal(["?view=history&tag=%C3%A7ay"], await Requests(() => controller.SelectTabAsync(TaskTab.History)));
        Assert.Equal(["?view=history"], await Requests(() => controller.SelectTagAsync(null)));
        Assert.Equal(["?view=overdue&tag=home", "?view=today&tag=home", "?view=upcoming&tag=home"],
            await Requests(() => controller.OpenTagAsync("home")));
        Assert.Equal((TaskTab.Tags, "home"), (controller.State.Tab, controller.State.Tag));

        await controller.LogoutAsync();
        Assert.Equal((TaskTab.Today, null, null), (controller.State.Tab, controller.State.Tag, controller.State.Tags));
    }

    [Fact]
    public void TagsTabExplainsHowToAddATagAndKeepsAnUnlistedSelection()
    {
        Assert.StartsWith("No tags yet. Add one to a task with #", new ClientState(Tab: TaskTab.Tags, Tags: []).TagHint);
        Assert.False(new ClientState(Tags: []).ShowTagFilter);
        var stale = new ClientState(Tag: "old", Tags: [new("home", 1)]);
        Assert.True(stale.ShowTagFilter);
        Assert.Equal(["All tags", "#old", "#home (1)"], stale.TagOptions.Select(option => option.Label));
    }

    [Fact]
    public void DeviceTimezoneIsProposedAsAnIanaId()
    {
        var windows = TimeZoneInfo.CreateCustomTimeZone("Pacific Standard Time", TimeSpan.FromHours(-8), "Pacific", "Pacific");
        Assert.Equal("America/Los_Angeles", DeviceTimezone.Propose(windows));
        var unknown = TimeZoneInfo.CreateCustomTimeZone("Not a zone", TimeSpan.Zero, "None", "None");
        Assert.Null(DeviceTimezone.Propose(unknown));
    }

    [Fact]
    public async Task RevocationClearsTheDeviceCredentialAndCachedPrivateData()
    {
        var credentials = new MemoryCredentials();
        using var handler = new ResponseHandler(_ => new(HttpStatusCode.Unauthorized)
        { Content = new StringContent("""{"error":"Authentication required"}""") });
        using var controller = new ClientController(credentials, "https://tasks.example.test",
            uri => new OutpostApi(uri, handler));
        await controller.RestoreAsync();
        Assert.Null(credentials.Token);
        Assert.Null(controller.State.User);
        Assert.Null(controller.State.Occurrences);
        Assert.NotNull(controller.State.Error);
    }

    private static HttpResponseMessage Json(string json, HttpStatusCode status = HttpStatusCode.OK) =>
        new(status) { Content = new StringContent(json, System.Text.Encoding.UTF8, "application/json") };

    private sealed class ResponseHandler(Func<HttpRequestMessage, HttpResponseMessage> respond) : HttpMessageHandler
    {
        protected override Task<HttpResponseMessage> SendAsync(HttpRequestMessage request, CancellationToken cancellationToken) =>
            Task.FromResult(respond(request));
    }
    private sealed class MemoryCredentials : ICredentialStore
    {
        public string? Token { get; set; } = "expired-test-credential";
        public string? Read(string server) => server == "https://tasks.example.test/" ? Token : null;
        public void Write(string server, string token) => Token = token;
        public void Clear(string server)
        {
            if (server == "https://tasks.example.test/") Token = null;
        }
        public void SaveServer(string server) { }
    }
}
