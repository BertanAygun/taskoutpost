using System.Globalization;
using System.Net;
using System.Net.Http.Headers;
using System.Net.Http.Json;
using System.Security.Cryptography;
using System.Text;
using System.Text.Json;
using System.Text.Json.Serialization;

namespace TaskOutpost.Core;

public enum Role { Admin, Member }
public enum AccountStatus { Pending, Active, Disabled }

public sealed record User(string Id, string DisplayName, string Email, Role Role, AccountStatus Status, DateTimeOffset CreatedAt, string? Timezone = null)
{
    public string ApproveLabel => $"Approve {DisplayName}";
    public string DisableLabel => $"Disable {DisplayName}";
    public string AdminLabel => $"Make {DisplayName} admin";
    public string MemberLabel => $"Make {DisplayName} member";
}

public enum RecurrenceMode { Fixed, AfterCompletion }
public enum IntervalUnit { Day, Week, Month, Year }
public enum OccurrenceStatus { Pending, Completed, NotDone, Cancelled }
public enum ClosureReason { Completed, Superseded, Cancelled }
public enum OccurrenceView { Today, Overdue, Upcoming, History, Undated }

public static class DateText
{
    public static string Format(DateOnly date) => date.ToString("yyyy-MM-dd", CultureInfo.InvariantCulture);
}

public sealed record RecurrenceInterval(int Count, IntervalUnit Unit);
public sealed record Recurrence(RecurrenceMode Mode, RecurrenceInterval Interval)
{
    [JsonIgnore]
    public string Label
    {
        get
        {
            var unit = Interval.Unit.ToString().ToLowerInvariant();
            var period = Interval.Count == 1 ? unit : $"{Interval.Count} {unit}s";
            return Mode == RecurrenceMode.AfterCompletion ? $"Every! {period} (after completion)" : $"Every {period}";
        }
    }
}

public sealed record PreviewDate(DateOnly Date, bool Conditional)
{
    public string Label => Conditional ? $"{DateText.Format(Date)} (depends on completion)" : DateText.Format(Date);
}
public sealed record Preview(string Title, DateOnly DueDate, Recurrence? Recurrence, string Timezone, DateOnly Today, string[] Warnings, PreviewDate[] Dates, string[]? Tags = null)
{
    public string[] Tags { get; init; } = Tags ?? [];
    public string TagsLabel => TagText.Format(Tags) is { Length: > 0 } text ? text : "None";
    public string DueLabel => $"Due: {DateText.Format(DueDate)}"
        + (Warnings.Contains("due_date_defaulted_to_today") ? " (defaulted to today)" : "");
    public string RecurrenceLabel => Recurrence?.Label ?? "Does not repeat";
}

public sealed record Occurrence(
    string Id, string DefinitionId, string RevisionId, string Title, DateOnly? DueDate, OccurrenceStatus Status,
    DateTimeOffset CreatedAt, DateTimeOffset? CompletedAt, DateTimeOffset? ClosedAt, ClosureReason? ClosureReason, Recurrence? Recurrence,
    string[]? Tags = null)
{
    public string[] Tags { get; init; } = Tags ?? [];
    [JsonIgnore]
    public TagLink[] TagLinks => [.. Tags.Select(name => new TagLink(name))];
    public string DueLabel => DueDate is { } due ? $"Due: {DateText.Format(due)}" : "No due date";
    public string RecurrenceLabel => Recurrence?.Label ?? "";
    public string CompleteLabel => $"Complete {Title}";
    public string StatusLabel => Status switch
    {
        OccurrenceStatus.Completed => CompletedAt is { } completed ? $"Completed: {completed.ToLocalTime():g}" : "Completed",
        OccurrenceStatus.NotDone => "Not done",
        OccurrenceStatus.Cancelled => "Cancelled",
        _ => "Pending",
    };
    public string StatusGlyph => Status switch
    {
        OccurrenceStatus.Completed => "\uE73E",
        OccurrenceStatus.NotDone => "\uE711",
        OccurrenceStatus.Cancelled => "\uE738",
        _ => "",
    };
}
public sealed record Definition(string Id, string Title, DateTimeOffset CreatedAt, string? Timezone, Recurrence? Recurrence, string[]? Tags = null)
{
    public string[] Tags { get; init; } = Tags ?? [];
}
public sealed record Created(Definition Definition, Occurrence Occurrence);
public sealed record OccurrenceList(Occurrence[] Items, DateOnly? Today, string? Timezone, DateTimeOffset AsOf);
public sealed record Completion(Occurrence Occurrence, Occurrence? NextOccurrence, DateOnly? NextDueDate);
public sealed record TagSummary(string Name, int Pending)
{
    public string Label => $"#{Name} ({Pending})";
}
public sealed record TagList(TagSummary[] Items);
public sealed record TagLink(string Name)
{
    public string Label => $"#{Name}";
    public string OpenLabel => $"Show tasks tagged {Name}";
}

public static class TagText
{
    public static string Format(IEnumerable<string> tags) => string.Join(" ", tags.Select(name => $"#{name}"));
}

public sealed record Me(User User);
public sealed record NativeStart(string RequestId, Uri VerificationUri, string VerificationCode, int ExpiresIn, int Interval);
public sealed record Credential(string Token, long ExpiresAt);
public sealed class ApiException(HttpStatusCode status, string message, string? code = null) : Exception(message)
{
    public HttpStatusCode Status { get; } = status;
    public string? Code { get; } = code;
}

public static class DeviceTimezone
{
    public static string? Propose(TimeZoneInfo zone)
    {
        if (zone.HasIanaId) return zone.Id;
        return TimeZoneInfo.TryConvertWindowsIdToIanaId(zone.Id, out var iana) ? iana : null;
    }
}
public static class ServerAddress
{
    public static Uri Parse(string input)
    {
        if (!Uri.TryCreate(input.Trim(), UriKind.Absolute, out var uri)
            || !(uri.Scheme == "https" || (uri.Scheme == "http" && uri.Host is "127.0.0.1" or "localhost" or "[::1]"))
            || uri.UserInfo.Length != 0 || uri.AbsolutePath != "/" || uri.Query.Length != 0 || uri.Fragment.Length != 0)
            throw new ArgumentException("Enter an HTTPS server origin without a path. HTTP is allowed only on loopback for local development.");
        return uri;
    }

    public static void ValidateBrowserUri(Uri server, Uri target)
    {
        if (!target.IsAbsoluteUri || target.GetLeftPart(UriPartial.Authority) != server.GetLeftPart(UriPartial.Authority)
            || !target.AbsolutePath.StartsWith("/auth/native/", StringComparison.Ordinal)
            || target.UserInfo.Length != 0 || target.Query.Length != 0 || target.Fragment.Length != 0)
            throw new InvalidOperationException("The server returned an invalid sign-in address.");
    }
}

public static class Pkce
{
    private static string Encode(byte[] bytes) => Convert.ToBase64String(bytes).TrimEnd('=').Replace('+', '-').Replace('/', '_');
    public static string Verifier() => Encode(RandomNumberGenerator.GetBytes(32));
    public static string Challenge(string verifier) => Encode(SHA256.HashData(Encoding.ASCII.GetBytes(verifier)));
}

public interface IOutpostApi : IDisposable
{
    string? Token { get; set; }
    Task<NativeStart> StartAsync(string challenge, CancellationToken cancellation);
    Task<Credential?> RedeemAsync(string id, string verifier, CancellationToken cancellation);
    Task<User> MeAsync(CancellationToken cancellation);
    Task<User> ProfileAsync(string name, CancellationToken cancellation);
    Task<User> UpdateTimezoneAsync(string timezone, CancellationToken cancellation);
    Task<Preview> PreviewAsync(string text, CancellationToken cancellation);
    Task<Created> CreateDefinitionAsync(Preview preview, Guid idempotencyKey, CancellationToken cancellation);
    Task<OccurrenceList> OccurrencesAsync(OccurrenceView view, string? tag, CancellationToken cancellation);
    Task<TagList> TagsAsync(CancellationToken cancellation);
    Task<Completion> CompleteAsync(string id, CancellationToken cancellation);
    Task<User[]> UsersAsync(CancellationToken cancellation);
    Task<User> UpdateUserAsync(string id, Role role, AccountStatus status, CancellationToken cancellation);
    Task LogoutAsync(CancellationToken cancellation);
}

public sealed class OutpostApi : IOutpostApi
{
    private readonly HttpClient client;
    private static readonly JsonSerializerOptions Json = new()
    {
        PropertyNamingPolicy = JsonNamingPolicy.SnakeCaseLower,
        Converters = { new JsonStringEnumConverter(JsonNamingPolicy.SnakeCaseLower, allowIntegerValues: false) }
    };
    public string? Token { get; set; }

    public OutpostApi(Uri server, HttpMessageHandler? handler = null)
    {
        client = new HttpClient(handler ?? new HttpClientHandler { AllowAutoRedirect = false, UseCookies = false })
        { BaseAddress = server, Timeout = TimeSpan.FromSeconds(20) };
    }

    private async Task<T?> SendAsync<T>(HttpMethod method, string path, object? body, CancellationToken cancellation, Guid? idempotencyKey = null)
    {
        using var request = new HttpRequestMessage(method, path);
        if (idempotencyKey is { } key) request.Headers.Add("Idempotency-Key", key.ToString("D"));
        if (body is not null) request.Content = JsonContent.Create(body, options: Json);
        if (Token is not null) request.Headers.Authorization = new AuthenticationHeaderValue("Bearer", Token);
        using var response = await client.SendAsync(request, cancellation).ConfigureAwait(false);
        if (!response.IsSuccessStatusCode)
        {
            string? message = null, code = null;
            try
            {
                var error = await response.Content.ReadFromJsonAsync<Dictionary<string, JsonElement>>(Json, cancellation).ConfigureAwait(false);
                if (error?.GetValueOrDefault("error") is { ValueKind: JsonValueKind.String } text) message = text.GetString();
                if (error?.GetValueOrDefault("code") is { ValueKind: JsonValueKind.String } value) code = value.GetString();
            }
            catch (JsonException) { }
            throw new ApiException(response.StatusCode, message ?? $"Request failed ({(int)response.StatusCode}). Please retry.", code);
        }
        if (response.StatusCode is HttpStatusCode.Accepted or HttpStatusCode.NoContent) return default;
        return await response.Content.ReadFromJsonAsync<T>(Json, cancellation).ConfigureAwait(false)
            ?? throw new JsonException("The server returned an empty response.");
    }

    private async Task<T> RequiredAsync<T>(HttpMethod method, string path, object? body, CancellationToken cancellation, Guid? idempotencyKey = null) =>
        await SendAsync<T>(method, path, body, cancellation, idempotencyKey).ConfigureAwait(false)
        ?? throw new JsonException("The server returned an empty response.");

    public Task<NativeStart> StartAsync(string challenge, CancellationToken cancellation) =>
        RequiredAsync<NativeStart>(HttpMethod.Post, "/api/v1/native/start", new { platform = "windows", code_challenge = challenge }, cancellation);
    public Task<Credential?> RedeemAsync(string id, string verifier, CancellationToken cancellation) =>
        SendAsync<Credential>(HttpMethod.Post, "/api/v1/native/token", new { request_id = id, code_verifier = verifier }, cancellation);
    public async Task<User> MeAsync(CancellationToken cancellation) => (await RequiredAsync<Me>(HttpMethod.Get, "/api/v1/me", null, cancellation)).User;
    public Task<User> ProfileAsync(string name, CancellationToken cancellation) => RequiredAsync<User>(HttpMethod.Patch, "/api/v1/me", new { display_name = name }, cancellation);
    public Task<User> UpdateTimezoneAsync(string timezone, CancellationToken cancellation) => RequiredAsync<User>(HttpMethod.Patch, "/api/v1/me", new { timezone }, cancellation);
    public Task<Preview> PreviewAsync(string text, CancellationToken cancellation) => RequiredAsync<Preview>(HttpMethod.Post, "/api/v1/task-previews", new { text }, cancellation);
    public Task<Created> CreateDefinitionAsync(Preview preview, Guid idempotencyKey, CancellationToken cancellation) =>
        RequiredAsync<Created>(HttpMethod.Post, "/api/v1/task-definitions",
            new { title = preview.Title, due_date = preview.DueDate, timezone = preview.Timezone, recurrence = preview.Recurrence, tags = preview.Tags }, cancellation, idempotencyKey);
    public Task<OccurrenceList> OccurrencesAsync(OccurrenceView view, string? tag, CancellationToken cancellation) =>
        RequiredAsync<OccurrenceList>(HttpMethod.Get, $"/api/v1/occurrences?view={view.ToString().ToLowerInvariant()}"
            + (tag is null ? "" : $"&tag={Uri.EscapeDataString(tag)}"), null, cancellation);
    public Task<TagList> TagsAsync(CancellationToken cancellation) => RequiredAsync<TagList>(HttpMethod.Get, "/api/v1/tags", null, cancellation);
    public Task<Completion> CompleteAsync(string id, CancellationToken cancellation) => RequiredAsync<Completion>(HttpMethod.Post, $"/api/v1/occurrences/{Uri.EscapeDataString(id)}/complete", null, cancellation);
    public Task<User[]> UsersAsync(CancellationToken cancellation) => RequiredAsync<User[]>(HttpMethod.Get, "/api/v1/users", null, cancellation);
    public Task<User> UpdateUserAsync(string id, Role role, AccountStatus status, CancellationToken cancellation) => RequiredAsync<User>(HttpMethod.Patch, $"/api/v1/users/{Uri.EscapeDataString(id)}", new { role, status }, cancellation);
    public async Task LogoutAsync(CancellationToken cancellation) => await SendAsync<object>(HttpMethod.Post, "/auth/logout", null, cancellation);
    public void Dispose() => client.Dispose();
}
