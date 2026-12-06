using System.Text.Json;
using System.Security.Cryptography;
using System.Text;
using TaskOutpost.Core;
using Windows.Security.Credentials;

namespace TaskOutpost.App;

internal sealed class Credentials : ICredentialStore
{
    private readonly PasswordVault vault = new();
    private readonly string settings;
    private readonly string credentialPrefix;
    public string Server { get; }
    private string Resource(string server) => $"{credentialPrefix}{server}";

    public Credentials()
    {
        var arguments = Environment.GetCommandLineArgs();
        var profile = Array.IndexOf(arguments, "--profile");
        var directory = profile >= 0 && profile + 1 < arguments.Length
            ? Path.GetFullPath(arguments[profile + 1])
            : Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "TaskOutpost");
        Directory.CreateDirectory(directory);
        credentialPrefix = profile >= 0
            ? $"TaskOutpost:{Convert.ToHexString(SHA256.HashData(Encoding.UTF8.GetBytes(directory.ToUpperInvariant())))}:"
            : "TaskOutpost:";
        settings = Path.Combine(directory, "settings.json");
        try { Server = JsonSerializer.Deserialize<Dictionary<string, string>>(File.ReadAllText(settings))?.GetValueOrDefault("server") ?? ""; }
        catch (Exception error) when (error is IOException or JsonException) { Server = ""; }
    }

    public string? Read(string server)
    {
        try
        {
            var credential = vault.Retrieve(Resource(server), "session");
            credential.RetrievePassword();
            return credential.Password;
        }
        catch (Exception error) when (error.HResult == unchecked((int)0x80070490)) { return null; }
    }

    public void Write(string server, string token)
    {
        Clear(server);
        vault.Add(new PasswordCredential(Resource(server), "session", token));
    }

    public void Clear(string server)
    {
        try { vault.Remove(vault.Retrieve(Resource(server), "session")); }
        catch (Exception error) when (error.HResult == unchecked((int)0x80070490)) { }
    }

    public void SaveServer(string server) =>
        File.WriteAllText(settings, JsonSerializer.Serialize(new Dictionary<string, string> { ["server"] = server }));
}
