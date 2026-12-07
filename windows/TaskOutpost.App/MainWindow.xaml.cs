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
    private string selected = "today";
    private TagOption[] renderedOptions = [];
    private bool renderingFilter;

    public MainWindow()
    {
        InitializeComponent();
        AppWindow.Resize(new SizeInt32(1100, 850));
        var credentials = new Credentials();
        controller = new ClientController(credentials, credentials.Server);
        ServerBox.Text = credentials.Server;
        controller.Changed += Render;
        Workspace.SelectedItem = TodayTab;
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
            UsersTab.Visibility = Show(user.Role == Role.Admin);
            if (selected == "users" && user.Role != Role.Admin)
                Workspace.SelectedItem = TodayTab;
            // Keep the navigation in step with the controller, for example after opening a tag from a task row.
            if (TaskTabFor(selected) is { } shown && shown != state.Tab)
                Workspace.SelectedItem = ItemFor(state.Tab);
        }
        else if (selected != "today") Workspace.SelectedItem = TodayTab;
        RenderTasks(state);
        UsersList.ItemsSource = state.Users ?? [];
    }

    private void RenderTasks(ClientState state)
    {
        var dated = state.User?.Timezone is not null;
        var tab = state.Tab;
        var tagged = tab == TaskTab.Tags && state.Tag is not null;
        TasksHeading.Text = tab == TaskTab.Tags ? "Tasks by tag" : tab.ToString();
        TimezonePanel.Visibility = Show(state.User is { Timezone: null });
        EntryPanel.Visibility = Show(dated && tab == TaskTab.Today);
        TagFilter.Visibility = Show(state.ShowTagFilter);
        var options = state.TagOptions;
        renderingFilter = true;
        if (!options.SequenceEqual(renderedOptions))
        {
            TagFilter.ItemsSource = options;
            renderedOptions = options;
        }
        TagFilter.SelectedItem = options.FirstOrDefault(option => option.Name == state.Tag);
        renderingFilter = false;
        TagHint.Text = state.TagHint ?? "";
        TagHint.Visibility = Show(state.TagHint is not null);
        PreviewPanel.Visibility = Show(state.Preview is not null && tab == TaskTab.Today);
        if (state.Preview is { } preview)
        {
            PreviewTitle.Text = $"Title: {preview.Title}";
            PreviewDue.Text = preview.DueLabel;
            PreviewRecurrence.Text = preview.RecurrenceLabel;
            PreviewTags.Text = $"Tags: {preview.TagsLabel}";
            PreviewDates.ItemsSource = preview.Dates;
        }
        var loaded = state.Occurrences is not null;
        var occurrences = state.Occurrences ?? new Occurrences([], [], [], [], [], null);
        OverdueSection.Visibility = Show(dated && (tab == TaskTab.Today || tagged));
        TodaySection.Visibility = Show(dated && (tab == TaskTab.Today || tagged));
        UpcomingSection.Visibility = Show(dated && (tab == TaskTab.Upcoming || tagged));
        HistorySection.Visibility = Show(tab == TaskTab.History);
        OverdueList.ItemsSource = occurrences.Overdue;
        TodayList.ItemsSource = occurrences.Today;
        UpcomingList.ItemsSource = occurrences.Upcoming;
        UndatedList.ItemsSource = occurrences.Undated;
        HistoryList.ItemsSource = occurrences.History;
        EmptyOverdue.Visibility = Show(loaded && occurrences.Overdue.Length == 0);
        EmptyToday.Visibility = Show(loaded && occurrences.Today.Length == 0);
        EmptyUpcoming.Visibility = Show(loaded && occurrences.Upcoming.Length == 0);
        UndatedPanel.Visibility = Show(tab == TaskTab.Today && occurrences.Undated.Length != 0);
        EmptyHistory.Visibility = Show(loaded && occurrences.History.Length == 0);
    }

    private static TaskTab? TaskTabFor(string tab) => Enum.TryParse<TaskTab>(tab, ignoreCase: true, out var value) ? value : null;

    private NavigationViewItem ItemFor(TaskTab tab) => tab switch
    {
        TaskTab.Upcoming => UpcomingTab,
        TaskTab.History => HistoryTab,
        TaskTab.Tags => TagsTab,
        _ => TodayTab,
    };

    private async void NavigationChanged(NavigationView sender, NavigationViewSelectionChangedEventArgs args)
    {
        if (args.SelectedItem is not NavigationViewItem { Tag: string tab }) return;
        selected = tab;
        var taskTab = TaskTabFor(tab);
        TasksPanel.Visibility = Show(taskTab is not null);
        ProfilePanel.Visibility = Show(tab == "profile");
        UsersPanel.Visibility = Show(tab == "users");
        if (taskTab is { } value && controller.State.User is not null) await controller.SelectTabAsync(value);
    }

    private async void TagFilterChanged(object sender, SelectionChangedEventArgs args)
    {
        if (renderingFilter || TagFilter.SelectedItem is not TagOption option) return;
        await controller.SelectTagAsync(option.Name);
    }

    private async void OpenTagClick(object sender, RoutedEventArgs args)
    {
        if (sender is HyperlinkButton { Tag: string tag }) await controller.OpenTagAsync(tag);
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
