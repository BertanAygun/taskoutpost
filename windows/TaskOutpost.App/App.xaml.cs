using Microsoft.UI.Xaml;

namespace TaskOutpost.App;

public partial class App : Application
{
    private Window? window;
    public App()
    {
        UnhandledException += (_, args) => Console.Error.WriteLine($"{args.Exception.GetType().Name}: {args.Exception.Message}");
        InitializeComponent();
    }
    protected override void OnLaunched(LaunchActivatedEventArgs args)
    {
        window = new MainWindow();
        window.Activate();
    }
}
