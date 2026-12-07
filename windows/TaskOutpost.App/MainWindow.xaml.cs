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
    private string? renderedTimezone;
    private string? previewedText;
    private bool timezoneRendered;
    private readonly string proposedTimezone = DeviceTimezone.Propose(TimeZoneInfo.Local) ?? "";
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
            RetryButton.Visibility = Show(state.Error is not null && state.User is not null);
            renderedError = state.Error;
            renderedNotice = state.Notice;
        }
        if (state.User is { } user)
        {
            Identity.Text = $"Signed in as {user.DisplayName}";
            Email.Text = $"Email: {user.Email}";
            if (renderedUser != user) NameBox.Text = user.DisplayName;
            renderedUser = user;
            if (!timezoneRendered || renderedTimezone != user.Timezone)
            {
                TimezoneBox.Text = user.Timezone ?? proposedTimezone;
                ProfileTimezoneBox.Text = user.Timezone ?? proposedTimezone;
                renderedTimezone = user.Timezone;
                timezoneRendered = true;
            }
            TimezonePanel.Visibility = Show(user.Timezone is null);
            EntryPanel.Visibility = Show(user.Timezone is not null);
            SectionsPanel.Visibility = Show(user.Timezone is not null);
            UsersTab.Visibility = Show(user.Role == Role.Admin);
            if (selected == "users" && user.Role != Role.Admin)
                Workspace.SelectedItem = Workspace.MenuItems[0];
        }
        PreviewPanel.Visibility = Show(state.Preview is not null);
        if (state.Preview is { } preview)
        {
            PreviewTitle.Text = $"Title: {preview.Title}";
            PreviewDue.Text = preview.DueLabel;
            PreviewRecurrence.Text = preview.RecurrenceLabel;
            PreviewDates.ItemsSource = preview.Dates;
        }
        var occurrences = state.Occurrences ?? new Occurrences([], [], [], [], [], null);
        OverdueList.ItemsSource = occurrences.Overdue;
        TodayList.ItemsSource = occurrences.Today;
        UpcomingList.ItemsSource = occurrences.Upcoming;
        UndatedList.ItemsSource = occurrences.Undated;
        HistoryList.ItemsSource = occurrences.History;
        EmptyOverdue.Visibility = Show(occurrences.Overdue.Length == 0);
        EmptyToday.Visibility = Show(occurrences.Today.Length == 0);
        EmptyUpcoming.Visibility = Show(occurrences.Upcoming.Length == 0);
        UndatedPanel.Visibility = Show(occurrences.Undated.Length != 0);
        EmptyHistory.Visibility = Show(occurrences.History.Length == 0);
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
    private async void ConfirmTimezoneClick(object sender, RoutedEventArgs args) => await controller.ConfirmTimezoneAsync(TimezoneBox.Text);
    private async void SaveTimezoneClick(object sender, RoutedEventArgs args) => await controller.ConfirmTimezoneAsync(ProfileTimezoneBox.Text);
    // TextChanged is raised asynchronously and can arrive after the preview; only edits invalidate it.
    private void TaskTextChanged(object sender, TextChangedEventArgs args)
    {
        if (TaskTextBox.Text != previewedText) controller.ClearPreview();
    }
    private async void PreviewClick(object sender, RoutedEventArgs args)
    {
        previewedText = TaskTextBox.Text;
        await controller.PreviewAsync(previewedText);
    }
    private void CancelPreviewClick(object sender, RoutedEventArgs args) => controller.ClearPreview();
    // Clear before reloading so text typed while lists refresh is kept.
    private async void ConfirmPreviewClick(object sender, RoutedEventArgs args) =>
        await controller.ConfirmPreviewAsync(() => TaskTextBox.Text = "");
    private async void CompleteClick(object sender, RoutedEventArgs args)
    {
        if (sender is Button { Tag: Occurrence occurrence }) await controller.CompleteAsync(occurrence.Id);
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
