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

public sealed record User(string Id, string DisplayName, string Email, Role Role, AccountStatus Status, DateTimeOffset CreatedAt)
{
    public string ApproveLabel => $"Approve {DisplayName}";
    public string DisableLabel => $"Disable {DisplayName}";
    public string AdminLabel => $"Make {DisplayName} admin";
    public string MemberLabel => $"Make {DisplayName} member";
}
public sealed record TaskItem(string Id, string Title, DateTimeOffset CreatedAt, DateTimeOffset? CompletedAt)
{
    public string CreatedLabel => $"Created: {CreatedAt.ToLocalTime():g}";
    public string CompletedLabel => CompletedAt is { } completed ? $"Completed: {completed.ToLocalTime():g}" : "";
    public string CompleteLabel => $"Complete {Title}";
    public bool CanComplete => CompletedAt is null;
}
public sealed record Me(User User);
public sealed record NativeStart(string RequestId, Uri VerificationUri, string VerificationCode, int ExpiresIn, int Interval);
public sealed record Credential(string Token, long ExpiresAt);
public sealed class ApiException(HttpStatusCode status, string message) : Exception(message)
{
    public HttpStatusCode Status { get; } = status;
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
    Task<TaskItem[]> TasksAsync(CancellationToken cancellation);
    Task<TaskItem> AddAsync(string title, CancellationToken cancellation);
    Task<TaskItem> CompleteAsync(string id, CancellationToken cancellation);
    Task<User> ProfileAsync(string name, CancellationToken cancellation);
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
        Converters = { new JsonStringEnumConverter(JsonNamingPolicy.CamelCase, allowIntegerValues: false) }
    };
    public string? Token { get; set; }

    public OutpostApi(Uri server, HttpMessageHandler? handler = null)
    {
        client = new HttpClient(handler ?? new HttpClientHandler { AllowAutoRedirect = false, UseCookies = false })
        { BaseAddress = server, Timeout = TimeSpan.FromSeconds(20) };
    }

    private async Task<T?> SendAsync<T>(HttpMethod method, string path, object? body, CancellationToken cancellation)
    {
        using var request = new HttpRequestMessage(method, path);
        if (body is not null) request.Content = JsonContent.Create(body, options: Json);
        if (Token is not null) request.Headers.Authorization = new AuthenticationHeaderValue("Bearer", Token);
        using var response = await client.SendAsync(request, cancellation).ConfigureAwait(false);
        if (!response.IsSuccessStatusCode)
        {
            string? message = null;
            try
            {
                var error = await response.Content.ReadFromJsonAsync<Dictionary<string, string>>(Json, cancellation).ConfigureAwait(false);
                message = error?.GetValueOrDefault("error");
            }
            catch (JsonException) { }
            throw new ApiException(response.StatusCode, message ?? $"Request failed ({(int)response.StatusCode}). Please retry.");
        }
        if (response.StatusCode is HttpStatusCode.Accepted or HttpStatusCode.NoContent) return default;
        return await response.Content.ReadFromJsonAsync<T>(Json, cancellation).ConfigureAwait(false)
            ?? throw new JsonException("The server returned an empty response.");
    }

    private async Task<T> RequiredAsync<T>(HttpMethod method, string path, object? body, CancellationToken cancellation) =>
        await SendAsync<T>(method, path, body, cancellation).ConfigureAwait(false)
        ?? throw new JsonException("The server returned an empty response.");

    public Task<NativeStart> StartAsync(string challenge, CancellationToken cancellation) =>
        RequiredAsync<NativeStart>(HttpMethod.Post, "/api/v1/native/start", new { platform = "windows", code_challenge = challenge }, cancellation);
    public Task<Credential?> RedeemAsync(string id, string verifier, CancellationToken cancellation) =>
        SendAsync<Credential>(HttpMethod.Post, "/api/v1/native/token", new { request_id = id, code_verifier = verifier }, cancellation);
    public async Task<User> MeAsync(CancellationToken cancellation) => (await RequiredAsync<Me>(HttpMethod.Get, "/api/v1/me", null, cancellation)).User;
    public Task<TaskItem[]> TasksAsync(CancellationToken cancellation) => RequiredAsync<TaskItem[]>(HttpMethod.Get, "/api/v1/tasks", null, cancellation);
    public Task<TaskItem> AddAsync(string title, CancellationToken cancellation) => RequiredAsync<TaskItem>(HttpMethod.Post, "/api/v1/tasks", new { title }, cancellation);
    public Task<TaskItem> CompleteAsync(string id, CancellationToken cancellation) => RequiredAsync<TaskItem>(HttpMethod.Post, $"/api/v1/tasks/{Uri.EscapeDataString(id)}/complete", null, cancellation);
    public Task<User> ProfileAsync(string name, CancellationToken cancellation) => RequiredAsync<User>(HttpMethod.Patch, "/api/v1/me", new { display_name = name }, cancellation);
    public Task<User[]> UsersAsync(CancellationToken cancellation) => RequiredAsync<User[]>(HttpMethod.Get, "/api/v1/users", null, cancellation);
    public Task<User> UpdateUserAsync(string id, Role role, AccountStatus status, CancellationToken cancellation) => RequiredAsync<User>(HttpMethod.Patch, $"/api/v1/users/{Uri.EscapeDataString(id)}", new { role, status }, cancellation);
    public async Task LogoutAsync(CancellationToken cancellation) => await SendAsync<object>(HttpMethod.Post, "/auth/logout", null, cancellation);
    public void Dispose() => client.Dispose();
}
