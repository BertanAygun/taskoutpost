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

    [Fact]
    public async Task NativeRequestsDoNotSendCookieOrOriginAndPreserveCompletion()
    {
        using var handler = new ResponseHandler(request =>
        {
            Assert.Equal("/api/v1/tasks/task/complete", request.RequestUri!.AbsolutePath);
            Assert.Equal("Bearer", request.Headers.Authorization?.Scheme);
            Assert.Equal("test-native-credential", request.Headers.Authorization?.Parameter);
            Assert.False(request.Headers.Contains("Cookie"));
            Assert.False(request.Headers.Contains("Origin"));
            return new(HttpStatusCode.OK) { Content = new StringContent("""{"id":"task","title":"Test","created_at":"2026-01-01T10:00:00.000Z","completed_at":"2026-01-01T11:00:00.000Z"}""") };
        });
        using var api = new OutpostApi(new Uri("https://tasks.example.test"), handler) { Token = "test-native-credential" };
        var task = await api.CompleteAsync("task", CancellationToken.None);
        Assert.Equal(DateTimeOffset.Parse("2026-01-01T11:00:00Z"), task.CompletedAt);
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
        Assert.Null(controller.State.Tasks);
        Assert.NotNull(controller.State.Error);
    }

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
