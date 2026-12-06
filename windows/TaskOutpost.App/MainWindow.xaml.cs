using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using TaskOutpost.Core;
using Windows.Graphics;

namespace TaskOutpost.App;

public sealed partial class MainWindow : Window
{
    private readonly ClientController controller;
    private User? renderedUser;
    private string? renderedError;
    private string? renderedNotice;
    private string selected = "tasks";

    public MainWindow()
    {
        InitializeComponent();
        AppWindow.Resize(new SizeInt32(1100, 850));
        var credentials = new Credentials();
        controller = new ClientController(credentials, credentials.Server);
        ServerBox.Text = credentials.Server;
        controller.Changed += Render;
        Workspace.SelectedItem = Workspace.MenuItems[0];
        Closed += (_, _) => { controller.Changed -= Render; controller.Dispose(); };
        ((FrameworkElement)Content).Loaded += async (_, _) => await controller.RestoreAsync();
        Render();
    }

    private static Visibility Show(bool value) => value ? Visibility.Visible : Visibility.Collapsed;

    private void Render()
    {
        var state = controller.State;
        Progress.Visibility = Show(state.Busy);
        SignInButton.IsEnabled = !state.Busy;
        ServerBox.IsEnabled = !state.Busy;
        LoginPanel.Visibility = Show(state.User is null);
        Workspace.Visibility = Show(state.User is not null);
        Workspace.IsEnabled = !state.Busy;
        PendingPanel.Visibility = Show(state.Pending is not null);
        if (state.Pending is { } pending)
        {
            VerificationCode.Text = $"Compare code: {pending.VerificationCode}";
            VerificationAddress.Text = pending.VerificationUri.AbsoluteUri;
            BrowserLink.NavigateUri = pending.VerificationUri;
        }
        if (state.Error != renderedError || state.Notice != renderedNotice)
        {
            Message.Message = state.Error ?? state.Notice ?? "";
            Message.Severity = state.Error is null ? InfoBarSeverity.Success : InfoBarSeverity.Error;
            Message.IsOpen = state.Error is not null || state.Notice is not null;
            renderedError = state.Error;
            renderedNotice = state.Notice;
        }
        if (state.User is { } user)
        {
            Identity.Text = $"Signed in as {user.DisplayName}";
            Email.Text = $"Email: {user.Email}";
            if (renderedUser != user) NameBox.Text = user.DisplayName;
            renderedUser = user;
            UsersTab.Visibility = Show(user.Role == Role.Admin);
            if (selected == "users" && user.Role != Role.Admin)
                Workspace.SelectedItem = Workspace.MenuItems[0];
        }
        var tasks = state.Tasks ?? [];
        PendingTasks.ItemsSource = tasks.Where(task => task.CompletedAt is null).ToArray();
        CompletedTasks.ItemsSource = tasks.Where(task => task.CompletedAt is not null).ToArray();
        EmptyTasks.Visibility = Show(tasks.All(task => task.CompletedAt is not null));
        EmptyHistory.Visibility = Show(tasks.All(task => task.CompletedAt is null));
        UsersList.ItemsSource = state.Users ?? [];
    }

    private void NavigationChanged(NavigationView sender, NavigationViewSelectionChangedEventArgs args)
    {
        if (args.SelectedItem is not NavigationViewItem { Tag: string tab }) return;
        selected = tab;
        TasksPanel.Visibility = Show(tab == "tasks");
        ProfilePanel.Visibility = Show(tab == "profile");
        UsersPanel.Visibility = Show(tab == "users");
    }

    private async void SignInClick(object sender, RoutedEventArgs args) => await controller.ConnectAsync(ServerBox.Text);
    private void CancelSignInClick(object sender, RoutedEventArgs args) => controller.CancelSignIn();
    private async void RefreshClick(object sender, RoutedEventArgs args) => await controller.RefreshAsync();
    private async void SignOutClick(object sender, RoutedEventArgs args) => await controller.LogoutAsync();
    private async void AddClick(object sender, RoutedEventArgs args)
    {
        await controller.AddAsync(TitleBox.Text);
        if (controller.State.Error is null) TitleBox.Text = "";
    }
    private async void CompleteClick(object sender, RoutedEventArgs args)
    {
        if (sender is Button { Tag: TaskItem task }) await controller.CompleteAsync(task.Id);
    }
    private async void SaveProfileClick(object sender, RoutedEventArgs args) => await controller.ProfileAsync(NameBox.Text);
    private async void ApproveClick(object sender, RoutedEventArgs args)
    {
        if (sender is Button { Tag: User user }) await controller.UpdateUserAsync(user, user.Role, AccountStatus.Active);
    }
    private async void DisableClick(object sender, RoutedEventArgs args)
    {
        if (sender is Button { Tag: User user }) await controller.UpdateUserAsync(user, user.Role, AccountStatus.Disabled);
    }
    private async void MakeAdminClick(object sender, RoutedEventArgs args)
    {
        if (sender is Button { Tag: User user }) await controller.UpdateUserAsync(user, Role.Admin, user.Status);
    }
    private async void MakeMemberClick(object sender, RoutedEventArgs args)
    {
        if (sender is Button { Tag: User user }) await controller.UpdateUserAsync(user, Role.Member, user.Status);
    }
}
