using System.Net;

namespace TaskOutpost.Core;

public interface ICredentialStore
{
    string? Read(string server);
    void Write(string server, string token);
    void Clear(string server);
    void SaveServer(string server);
}

public sealed record ClientState(
    string Server = "", User? User = null, TaskItem[]? Tasks = null, User[]? Users = null,
    bool Busy = false, NativeStart? Pending = null, string? Error = null, string? Notice = null);

public sealed class ClientController(ICredentialStore credentials, string server, Func<Uri, IOutpostApi>? factory = null) : IDisposable
{
    public ClientState State { get; private set; } = new(Server: server);
    public event Action? Changed;
    private IOutpostApi? api;
    private CancellationTokenSource? signIn;
    private readonly CancellationTokenSource lifetime = new();
    private readonly Func<Uri, IOutpostApi> createApi = factory ?? (uri => new OutpostApi(uri));
    private void Set(ClientState state) { State = state; Changed?.Invoke(); }

    private async Task RunAsync(Func<CancellationToken, Task> action, CancellationToken cancellation)
    {
        Set(State with { Busy = true, Error = null, Notice = null });
        try { await action(cancellation); }
        catch (OperationCanceledException) when (cancellation.IsCancellationRequested) { }
        catch (Exception error)
        {
            if (error is ApiException { Status: HttpStatusCode.Unauthorized })
            {
                credentials.Clear(State.Server);
                if (api is not null) api.Token = null;
                Set(new ClientState(Server: State.Server, Busy: true));
            }
            Set(State with { Error = error is HttpRequestException ? "Could not reach the server. Please retry." : error.Message });
        }
        finally { Set(State with { Busy = false, Pending = null }); }
    }

    private async Task LoadAsync(CancellationToken cancellation)
    {
        var client = api ?? throw new InvalidOperationException("Please sign in first.");
        var user = await client.MeAsync(cancellation);
        var tasks = await client.TasksAsync(cancellation);
        var users = user.Role == Role.Admin ? await client.UsersAsync(cancellation) : [];
        Set(State with { User = user, Tasks = tasks, Users = users });
    }

    public Task RestoreAsync() => RunAsync(async cancellation =>
    {
        if (string.IsNullOrWhiteSpace(State.Server)) return;
        var uri = ServerAddress.Parse(State.Server);
        Set(State with { Server = uri.AbsoluteUri });
        var token = credentials.Read(uri.AbsoluteUri);
        if (token is null) return;
        api = createApi(uri);
        api.Token = token;
        await LoadAsync(cancellation);
    }, lifetime.Token);

    public Task ConnectAsync(string address)
    {
        if (State.Busy) return Task.CompletedTask;
        signIn?.Dispose();
        signIn = CancellationTokenSource.CreateLinkedTokenSource(lifetime.Token);
        return RunAsync(async cancellation =>
        {
            var uri = ServerAddress.Parse(address);
            Set(State with { Server = uri.AbsoluteUri });
            credentials.SaveServer(uri.AbsoluteUri);
            api?.Dispose();
            api = createApi(uri);
            api.Token = credentials.Read(uri.AbsoluteUri);
            if (api.Token is not null) { await LoadAsync(cancellation); return; }
            var verifier = Pkce.Verifier();
            var request = await api.StartAsync(Pkce.Challenge(verifier), cancellation);
            ServerAddress.ValidateBrowserUri(uri, request.VerificationUri);
            if (request.ExpiresIn is < 1 or > 600 || request.Interval is < 2 or > 30)
                throw new InvalidOperationException("The server returned an invalid sign-in expiry.");
            Set(State with { Pending = request });
            var end = DateTimeOffset.UtcNow.AddSeconds(request.ExpiresIn);
            while (DateTimeOffset.UtcNow < end)
            {
                await Task.Delay(TimeSpan.FromSeconds(request.Interval), cancellation);
                var credential = await api.RedeemAsync(request.RequestId, verifier, cancellation);
                if (credential is null) continue;
                credentials.Write(State.Server, credential.Token);
                api.Token = credential.Token;
                await LoadAsync(cancellation);
                return;
            }
            throw new InvalidOperationException("Sign-in expired. Please start again.");
        }, signIn.Token);
    }

    public void CancelSignIn() => signIn?.Cancel();
    public Task RefreshAsync() => RunAsync(LoadAsync, lifetime.Token);
    public Task AddAsync(string title) => RunAsync(async cancellation =>
    {
        await api!.AddAsync(title.Trim(), cancellation);
        await LoadAsync(cancellation);
    }, lifetime.Token);
    public Task CompleteAsync(string id) => RunAsync(async cancellation =>
    {
        await api!.CompleteAsync(id, cancellation);
        await LoadAsync(cancellation);
    }, lifetime.Token);
    public Task ProfileAsync(string name) => RunAsync(async cancellation =>
    {
        await api!.ProfileAsync(name.Trim(), cancellation);
        await LoadAsync(cancellation);
        Set(State with { Notice = "Profile saved." });
    }, lifetime.Token);
    public Task UpdateUserAsync(User user, Role role, AccountStatus status) => RunAsync(async cancellation =>
    {
        await api!.UpdateUserAsync(user.Id, role, status, cancellation);
        await LoadAsync(cancellation);
    }, lifetime.Token);
    public Task LogoutAsync() => RunAsync(async cancellation =>
    {
        await api!.LogoutAsync(cancellation);
        credentials.Clear(State.Server);
        api.Dispose();
        api = null;
        Set(new ClientState(Server: State.Server, Busy: true));
    }, lifetime.Token);
    public void Dispose()
    {
        lifetime.Cancel();
        signIn?.Cancel();
        api?.Dispose();
        signIn?.Dispose();
        lifetime.Dispose();
    }
}
