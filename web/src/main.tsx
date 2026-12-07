import { useEffect, useState, type FormEvent, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import {
  ApiError,
  browserTimezone,
  errorMessage,
  recurrenceLabel,
  request,
  type Completion,
  type Created,
  type Me,
  type NewDefinition,
  type Occurrence,
  type OccurrenceList,
  type Preview,
  type Status,
  type TagList,
  type TagSummary,
  type User,
  type NativeRequest,
} from "./api";
import "./style.css";

function App() {
  const [status, setStatus] = useState<Status | null>(null);
  const [me, setMe] = useState<Me | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState("");
  const [native, setNative] = useState<NativeRequest | null>(null);

  useEffect(() => {
    let cancelled = false;
    async function load() {
      try {
        const [status, me, native] = await Promise.all([
          request<Status>("/api/v1/status"),
          request<Me>("/api/v1/me").catch((error: unknown) => {
            if (error instanceof ApiError && error.status === 401) return null;
            throw error;
          }),
          request<NativeRequest | undefined>("/api/v1/native/request"),
        ]);
        if (!cancelled) {
          setStatus(status);
          setMe(me);
          setNative(native ?? null);
        }
      } catch (error) {
        if (!cancelled) setError(errorMessage(error));
      } finally {
        if (!cancelled) setLoading(false);
      }
    }
    void load();
    return () => {
      cancelled = true;
    };
  }, []);

  function handleError(error: unknown) {
    if (error instanceof ApiError && error.status === 401) {
      setMe(null);
      setError("Your session has ended. Please sign in again.");
    } else {
      setError(errorMessage(error));
    }
  }

  return (
    <main>
      <header className="masthead">
        <div>
          <p className="eyebrow">A little less to keep in your head</p>
          <h1>Task Outpost</h1>
        </div>
        {me && (
          <span className="identity">Signed in as {me.user.display_name}</span>
        )}
      </header>
      {error && (
        <div role="alert" className="message error">
          {error}
        </div>
      )}
      {native && (
        <NativeApproval request={native} me={me} onError={handleError} />
      )}
      {loading ? (
        <p role="status">Loading your outpost...</p>
      ) : me ? (
        <Workspace
          me={me}
          setMe={setMe}
          onError={handleError}
          clearError={() => setError("")}
        />
      ) : status ? (
        <SignIn status={status} onError={handleError} />
      ) : (
        <button onClick={() => window.location.reload()}>Retry</button>
      )}
    </main>
  );
}

function NativeApproval({
  request: native,
  me,
  onError,
}: {
  request: NativeRequest;
  me: Me | null;
  onError: (error: unknown) => void;
}) {
  const [approved, setApproved] = useState(native.approved);
  const [busy, setBusy] = useState(false);
  const platform = native.platform === "android" ? "Android" : "Windows";
  async function approve() {
    if (!me) return;
    setBusy(true);
    try {
      await request<void>("/api/v1/native/request", {
        method: "POST",
        csrf: me.csrf_token,
      });
      setApproved(true);
    } catch (error) {
      onError(error);
    } finally {
      setBusy(false);
    }
  }
  return (
    <section className="card" aria-label="App sign-in approval">
      <h2>Sign in to Task Outpost for {platform}</h2>
      {approved ? (
        <p role="status">Approved. You can return to the {platform} app.</p>
      ) : (
        <>
          <p>
            Only approve if you started sign-in in your app and its code
            matches: <strong>{native.verification_code}</strong>
          </p>
          {me ? (
            <button disabled={busy} onClick={() => void approve()}>
              Approve {platform} sign-in as {me.user.display_name}
            </button>
          ) : (
            <p>Sign in below, then approve this request.</p>
          )}
        </>
      )}
    </section>
  );
}

function SignIn({
  status,
  onError,
}: {
  status: Status;
  onError: (error: unknown) => void;
}) {
  const [secret, setSecret] = useState("");
  const [busy, setBusy] = useState(false);
  const result = new URLSearchParams(window.location.search).get("auth");
  const message =
    result === "pending"
      ? "Your account is awaiting admin approval. Sign in again after approval."
      : result === "disabled"
        ? "Your account is disabled. Contact your family admin."
        : result === "failed"
          ? "Sign-in failed. Please try again or check the provider configuration."
          : "";

  async function signIn(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    try {
      const { url } = await request<{ url: string }>("/auth/login", {
        method: "POST",
        body: {
          bootstrap_secret: status.bootstrap_required ? secret : undefined,
        },
      });
      window.location.assign(url);
    } catch (error) {
      setBusy(false);
      onError(error);
    }
  }

  return (
    <section className="card welcome">
      <h2>Your tasks. One quiet place.</h2>
      <p>Sign in to add tasks and keep track of what you have finished.</p>
      {message && (
        <p role={result === "failed" ? "alert" : "status"} className="message">
          {message}
        </p>
      )}
      <form onSubmit={(event) => void signIn(event)}>
        {status.bootstrap_required && (
          <div>
            <p>
              This is a new installation. The first user becomes the family
              admin.
            </p>
            <label htmlFor="bootstrap">Bootstrap secret</label>
            <input
              id="bootstrap"
              type="password"
              autoComplete="off"
              required
              value={secret}
              onChange={(event) => setSecret(event.target.value)}
            />
            <p className="hint">
              Use the secret from the server configuration. It is only needed
              for initial setup.
            </p>
          </div>
        )}
        <button disabled={busy}>
          {busy ? "Redirecting..." : `Sign in with ${status.provider_name}`}
        </button>
      </form>
    </section>
  );
}

type WorkspaceProps = {
  me: Me;
  setMe: (value: Me | null) => void;
  onError: (error: unknown) => void;
  clearError: () => void;
};

type TaskTab = "today" | "upcoming" | "history" | "tags";
type Tab = TaskTab | "profile" | "users";

const tabLabels: Record<Tab, string> = {
  today: "Today",
  upcoming: "Upcoming",
  history: "History",
  tags: "Tags",
  profile: "Profile",
  users: "Users",
};

function Workspace({ me, setMe, onError, clearError }: WorkspaceProps) {
  const [tab, setTab] = useState<Tab>("today");
  // Shared by every task tab; it lives here so it clears on sign-out.
  const [tag, setTag] = useState("");
  const [busy, setBusy] = useState(false);
  async function signOut() {
    clearError();
    setBusy(true);
    try {
      await request<void>("/auth/logout", {
        method: "POST",
        csrf: me.csrf_token,
      });
      window.history.replaceState(null, "", "/");
      setMe(null);
    } catch (error) {
      onError(error);
    } finally {
      setBusy(false);
    }
  }
  const tabs: Tab[] = ["today", "upcoming", "history", "tags", "profile"];
  if (me.user.role === "admin") tabs.push("users");
  return (
    <>
      <nav aria-label="Main navigation">
        {tabs.map((item) => (
          <button
            key={item}
            aria-current={tab === item ? "page" : undefined}
            onClick={() => {
              clearError();
              setTab(item);
            }}
          >
            {tabLabels[item]}
          </button>
        ))}
        <button
          className="signout"
          onClick={() => void signOut()}
          disabled={busy}
        >
          Sign out
        </button>
      </nav>
      {tab === "profile" ? (
        <Profile
          me={me}
          onUser={(user) => setMe({ ...me, user })}
          onError={onError}
          clearError={clearError}
        />
      ) : tab === "users" ? (
        me.user.role === "admin" && (
          <Users
            me={me}
            onUser={(user) => {
              if (user.id === me.user.id) {
                if (user.status !== "active") setMe(null);
                else {
                  setMe({ ...me, user });
                  if (user.role !== "admin") setTab("today");
                }
              }
            }}
            onError={onError}
            clearError={clearError}
          />
        )
      ) : (
        <>
          {!me.user.timezone && (
            <TimezonePrompt
              me={me}
              onUser={(user) => setMe({ ...me, user })}
              onError={onError}
              clearError={clearError}
            />
          )}
          <TaskView
            key={me.user.timezone ?? ""}
            tab={tab}
            tag={tag}
            onTag={setTag}
            onOpenTag={(name) => {
              clearError();
              setTag(name);
              setTab("tags");
            }}
            csrf={me.csrf_token}
            timezone={me.user.timezone ?? null}
            onError={onError}
            clearError={clearError}
          />
        </>
      )}
    </>
  );
}

function TimezonePrompt({
  me,
  onUser,
  onError,
  clearError,
}: {
  me: Me;
  onUser: (user: User) => void;
  onError: (error: unknown) => void;
  clearError: () => void;
}) {
  const zone = browserTimezone();
  const [busy, setBusy] = useState(false);
  async function confirm() {
    clearError();
    setBusy(true);
    try {
      const user = await request<User>("/api/v1/me", {
        method: "PATCH",
        csrf: me.csrf_token,
        body: { timezone: zone },
      });
      onUser(user);
    } catch (error) {
      onError(error);
    } finally {
      setBusy(false);
    }
  }
  return (
    <section className="card notice" aria-labelledby="timezone-heading">
      <h2 id="timezone-heading">Confirm your timezone</h2>
      <p>
        Task Outpost uses your timezone to decide which tasks are due today.
        Your browser reports <strong>{zone}</strong>.
      </p>
      <button disabled={busy} onClick={() => void confirm()}>
        {busy ? "Saving..." : `Use ${zone}`}
      </button>
      <p className="hint">You can change it later in your profile.</p>
    </section>
  );
}

type View = "overdue" | "today" | "upcoming" | "undated" | "history";
type Lists = Partial<Record<View, Occurrence[]>>;

const tabViews: Record<TaskTab, View[]> = {
  today: ["overdue", "today", "undated"],
  upcoming: ["upcoming"],
  history: ["history"],
  tags: ["overdue", "today", "upcoming"],
};

const tabHeadings: Record<TaskTab, string> = {
  today: "Due now",
  upcoming: "Upcoming tasks",
  history: "Task history",
  tags: "Tasks by tag",
};

const confirmErrors: Record<string, string> = {
  timezone_changed:
    "Your timezone changed since this preview. Preview the task again.",
  timezone_required: "Confirm your timezone before adding tasks.",
  idempotency_conflict:
    "This confirmation no longer matches the preview. Preview the task again.",
  due_date_in_past:
    "The due date is now in the past. Preview the task again to pick a new date.",
};

function TaskView({
  tab,
  tag,
  onTag,
  onOpenTag,
  csrf,
  timezone,
  onError,
  clearError,
}: {
  tab: TaskTab;
  tag: string;
  onTag: (tag: string) => void;
  onOpenTag: (tag: string) => void;
  csrf: string;
  timezone: string | null;
  onError: (error: unknown) => void;
  clearError: () => void;
}) {
  // Lists are tagged with the tab and filter they were loaded for, so a
  // refresh keeps the current rows while a tab or filter change shows loading.
  const [loaded, setLoaded] = useState<{ key: string; lists: Lists } | null>(
    null,
  );
  const [tags, setTags] = useState<TagSummary[]>([]);
  const [loadError, setLoadError] = useState(false);
  const [attempt, setAttempt] = useState(0);
  const [text, setText] = useState("");
  const [preview, setPreview] = useState<Preview | null>(null);
  // One key per confirmed preview, reused if the same confirmation is retried.
  const [idempotencyKey, setIdempotencyKey] = useState("");
  const [busy, setBusy] = useState<"preview" | "confirm" | null>(null);
  const [completing, setCompleting] = useState<string | null>(null);
  const [notice, setNotice] = useState<ReactNode>(null);
  const key = `${tab}\n${tag}`;
  useEffect(() => {
    let cancelled = false;
    setLoadError(false);
    const wanted = tab === "tags" && !tag ? [] : tabViews[tab];
    const filter = tag ? `&tag=${encodeURIComponent(tag)}` : "";
    Promise.all([
      request<TagList>("/api/v1/tags"),
      ...wanted.map((view) =>
        request<OccurrenceList>(`/api/v1/occurrences?view=${view}${filter}`),
      ),
    ])
      .then(([tagList, ...results]) => {
        if (cancelled) return;
        const lists: Lists = {};
        wanted.forEach((view, index) => {
          lists[view] = results[index].items;
        });
        setTags(tagList.items);
        setLoaded({ key, lists });
      })
      .catch((error: unknown) => {
        if (!cancelled) {
          setLoadError(true);
          onError(error);
        }
      });
    return () => {
      cancelled = true;
    };
    // The callback only reports errors; retry and mutations drive loading.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key, attempt]);
  useEffect(() => setNotice(null), [tab]);

  const lists = loaded?.key === key ? loaded.lists : null;
  const refresh = () => setAttempt((n) => n + 1);

  function discardPreview() {
    setPreview(null);
    setIdempotencyKey("");
  }

  async function showPreview(event: FormEvent) {
    event.preventDefault();
    clearError();
    setNotice(null);
    setBusy("preview");
    try {
      const result = await request<Preview>("/api/v1/task-previews", {
        method: "POST",
        csrf,
        body: { text },
      });
      setPreview(result);
      setIdempotencyKey(crypto.randomUUID());
    } catch (error) {
      discardPreview();
      onError(error);
    } finally {
      setBusy(null);
    }
  }

  async function confirm() {
    if (!preview) return;
    clearError();
    setBusy("confirm");
    const body: NewDefinition = {
      title: preview.title,
      due_date: preview.due_date,
      timezone: preview.timezone,
      recurrence: preview.recurrence,
      tags: preview.tags,
    };
    try {
      const created = await request<Created>("/api/v1/task-definitions", {
        method: "POST",
        csrf,
        body,
        headers: { "Idempotency-Key": idempotencyKey },
      });
      discardPreview();
      setText("");
      setNotice(<>Added {created.occurrence.title}.</>);
      refresh();
    } catch (error) {
      if (error instanceof ApiError && confirmErrors[error.code]) {
        discardPreview();
        onError(new Error(confirmErrors[error.code]));
      } else {
        onError(error);
      }
    } finally {
      setBusy(null);
    }
  }

  async function complete(occurrence: Occurrence) {
    clearError();
    setNotice(null);
    setCompleting(occurrence.id);
    try {
      const result = await request<Completion>(
        `/api/v1/occurrences/${occurrence.id}/complete`,
        { method: "POST", csrf },
      );
      setNotice(
        <>
          Completed {occurrence.title}.
          {result.next_due_date && (
            <>
              {" "}
              Next: <DateOnly value={result.next_due_date} />
            </>
          )}
        </>,
      );
      refresh();
    } catch (error) {
      onError(error);
      if (error instanceof ApiError && error.status === 409) refresh();
    } finally {
      setCompleting(null);
    }
  }

  function tagButtons(item: Occurrence) {
    if (item.tags.length === 0) return null;
    return (
      <p className="tags">
        {item.tags.map((name) => (
          <button
            key={name}
            className="tag"
            aria-label={`Show tasks tagged ${name}`}
            onClick={() => onOpenTag(name)}
          >
            #{name}
          </button>
        ))}
      </p>
    );
  }

  function pending(
    label: string,
    items: Occurrence[],
    empty: string,
    heading = true,
  ) {
    const due = label !== "Upcoming";
    return (
      <>
        {heading && (
          <h3>
            {label} <span className="count">{items.length}</span>
          </h3>
        )}
        {items.length === 0 && <p className="hint">{empty}</p>}
        <ul className="task-list" aria-label={label}>
          {items.map((item) => (
            <li key={item.id}>
              <div>
                <strong>{item.title}</strong>
                <p className="hint">
                  {item.due_date ? (
                    <>
                      Due <DateOnly value={item.due_date} />
                    </>
                  ) : (
                    <>
                      No due date | Created <DateTime value={item.created_at} />
                    </>
                  )}
                  {item.recurrence && (
                    <> | {recurrenceLabel(item.recurrence)}</>
                  )}
                </p>
                {tagButtons(item)}
              </div>
              {due && (
                <button
                  className="secondary"
                  aria-label={`Complete ${item.title}`}
                  disabled={completing !== null}
                  onClick={() => void complete(item)}
                >
                  {completing === item.id ? "Completing..." : "Complete"}
                </button>
              )}
            </li>
          ))}
        </ul>
      </>
    );
  }

  function history(items: Occurrence[]) {
    return (
      <>
        {items.length === 0 && (
          <p className="hint">Finished and missed tasks will stay here.</p>
        )}
        <ul className="task-list history" aria-label="History">
          {items.map((item) => (
            <li key={item.id} className={item.status}>
              <div>
                <strong>{item.title}</strong>
                <p className="hint">
                  <span className={`badge ${item.status}`}>
                    {statusLabels[item.status]}
                  </span>
                  {item.due_date && (
                    <>
                      {" "}
                      | Due <DateOnly value={item.due_date} />
                    </>
                  )}
                  {item.completed_at ? (
                    <>
                      {" "}
                      | Completed <DateTime value={item.completed_at} />
                    </>
                  ) : (
                    item.closed_at && (
                      <>
                        {" "}
                        | Closed <DateTime value={item.closed_at} />
                      </>
                    )
                  )}
                  {item.recurrence && (
                    <> | {recurrenceLabel(item.recurrence)}</>
                  )}
                </p>
                {tagButtons(item)}
              </div>
            </li>
          ))}
        </ul>
      </>
    );
  }

  function tagFilter() {
    const known = tags.some((item) => item.name === tag);
    if (tags.length === 0 && !tag) {
      return tab === "tags" ? (
        <p className="hint">
          No tags yet. Add one to a task with #, for example "Water the plants
          every 3 days #home".
        </p>
      ) : null;
    }
    return (
      <div className="tag-filter">
        <label htmlFor="tag-filter">Tag</label>
        <select
          id="tag-filter"
          value={tag}
          onChange={(event) => {
            clearError();
            onTag(event.target.value);
          }}
        >
          {tab === "tags" ? (
            <option value="" disabled>
              Choose a tag
            </option>
          ) : (
            <option value="">All tags</option>
          )}
          {tag && !known && <option value={tag}>#{tag}</option>}
          {tags.map((item) => (
            <option key={item.name} value={item.name}>
              #{item.name} ({item.pending})
            </option>
          ))}
        </select>
      </div>
    );
  }

  function entry() {
    return (
      <>
        {timezone ? (
          <form
            className="task-form"
            onSubmit={(event) => void showPreview(event)}
          >
            <div>
              <label htmlFor="task-text">What needs doing?</label>
              <input
                id="task-text"
                value={text}
                maxLength={500}
                required
                readOnly={busy !== null}
                aria-describedby="task-text-hint"
                onChange={(event) => {
                  setText(event.target.value);
                  discardPreview();
                }}
                placeholder="Water the plants every 3 days #home"
              />
            </div>
            <button disabled={busy !== null || !text.trim()}>
              {busy === "preview" ? "Checking..." : "Preview"}
            </button>
          </form>
        ) : (
          <p className="hint">
            Confirm your timezone above to add tasks with due dates.
          </p>
        )}
        {timezone && (
          <p className="hint" id="task-text-hint">
            Add a date such as "tomorrow" or "2027-03-14", and "every 3 days" or
            "every! 2 weeks" (counted from completion) to repeat. Add #tags such
            as #home to group tasks.
          </p>
        )}
        {preview && (
          <section className="preview" aria-label="Task preview">
            <h3>Check before adding</h3>
            <dl>
              <dt>Title</dt>
              <dd>{preview.title}</dd>
              <dt>Due</dt>
              <dd>
                <DateOnly value={preview.due_date} />
              </dd>
              <dt>Repeats</dt>
              <dd>
                {preview.recurrence
                  ? recurrenceLabel(preview.recurrence)
                  : "Does not repeat"}
              </dd>
              <dt>Tags</dt>
              <dd>
                {preview.tags.length > 0
                  ? preview.tags.map((name) => `#${name}`).join(" ")
                  : "None"}
              </dd>
            </dl>
            {preview.warnings.includes("due_date_defaulted_to_today") && (
              <p className="message warning">
                No date was given, so this task is due today.
              </p>
            )}
            {preview.recurrence && (
              <>
                <h4 id="preview-dates">Upcoming dates</h4>
                <ol aria-labelledby="preview-dates">
                  {preview.dates.map((date) => (
                    <li key={date.date}>
                      <DateOnly value={date.date} />
                      {date.conditional && (
                        <span className="conditional">
                          {" "}
                          (after the previous one is completed)
                        </span>
                      )}
                    </li>
                  ))}
                </ol>
              </>
            )}
            <div className="actions">
              <button disabled={busy !== null} onClick={() => void confirm()}>
                {busy === "confirm" ? "Adding..." : "Confirm task"}
              </button>
              <button
                className="secondary"
                disabled={busy !== null}
                onClick={discardPreview}
              >
                Cancel
              </button>
            </div>
          </section>
        )}
      </>
    );
  }

  function content(lists: Lists) {
    const list = (view: View) => lists[view] ?? [];
    switch (tab) {
      case "today":
        return (
          <>
            {pending("Overdue", list("overdue"), "Nothing overdue.")}
            {pending("Today", list("today"), "Nothing due today.")}
            {list("undated").length > 0 &&
              pending("Undated", list("undated"), "")}
          </>
        );
      case "upcoming":
        return pending(
          "Upcoming",
          list("upcoming"),
          "Nothing scheduled ahead.",
          false,
        );
      case "history":
        return history(list("history"));
      case "tags":
        return tag ? (
          <>
            {pending("Overdue", list("overdue"), "Nothing overdue.")}
            {pending("Today", list("today"), "Nothing due today.")}
            {pending("Upcoming", list("upcoming"), "Nothing scheduled ahead.")}
          </>
        ) : tags.length > 0 ? (
          <p className="hint">
            Choose a tag to see its overdue, today, and upcoming tasks.
          </p>
        ) : null;
    }
  }

  return (
    <section className="card">
      <h2>{tabHeadings[tab]}</h2>
      <div role="status" aria-live="polite">
        {notice && <p className="message">{notice}</p>}
      </div>
      {loadError ? (
        <button
          onClick={() => {
            clearError();
            refresh();
          }}
        >
          Retry loading tasks
        </button>
      ) : (
        // The filter and entry form stay mounted while lists reload so
        // keyboard focus is not lost when the tag changes.
        <>
          {loaded && tagFilter()}
          {tab === "today" && entry()}
          {lists === null ? (
            <p role="status">Loading tasks...</p>
          ) : (
            content(lists)
          )}
        </>
      )}
    </section>
  );
}

const statusLabels: Record<Occurrence["status"], string> = {
  pending: "Pending",
  completed: "Completed",
  not_done: "Not done",
  cancelled: "Cancelled",
};

function DateTime({ value }: { value: string }) {
  return <time dateTime={value}>{new Date(value).toLocaleString()}</time>;
}

// Due dates are calendar dates; format them in UTC so they never shift.
function DateOnly({ value }: { value: string }) {
  const [year, month, day] = value.split("-").map(Number);
  const label = new Date(Date.UTC(year, month - 1, day)).toLocaleDateString(
    undefined,
    {
      timeZone: "UTC",
      weekday: "short",
      year: "numeric",
      month: "short",
      day: "numeric",
    },
  );
  return <time dateTime={value}>{label}</time>;
}

function Profile({
  me,
  onUser,
  onError,
  clearError,
}: {
  me: Me;
  onUser: (user: User) => void;
  onError: (error: unknown) => void;
  clearError: () => void;
}) {
  const [name, setName] = useState(me.user.display_name);
  const [zone, setZone] = useState(me.user.timezone ?? browserTimezone());
  const [busy, setBusy] = useState(false);
  const [saved, setSaved] = useState("");
  async function save(
    event: FormEvent,
    body: { display_name?: string; timezone?: string },
    message: string,
  ) {
    event.preventDefault();
    clearError();
    setSaved("");
    setBusy(true);
    try {
      const user = await request<User>("/api/v1/me", {
        method: "PATCH",
        csrf: me.csrf_token,
        body,
      });
      onUser(user);
      setSaved(message);
    } catch (error) {
      onError(error);
    } finally {
      setBusy(false);
    }
  }
  return (
    <section className="card narrow">
      <h2>Your profile</h2>
      <form
        onSubmit={(event) =>
          void save(event, { display_name: name }, "Profile saved.")
        }
      >
        <label htmlFor="display-name">Display name</label>
        <input
          id="display-name"
          value={name}
          onChange={(event) => {
            setName(event.target.value);
            setSaved("");
          }}
          maxLength={100}
          required
        />
        <label htmlFor="email">Email</label>
        <input id="email" type="email" value={me.user.email} readOnly />
        <p className="hint">
          Email is managed by your identity provider and refreshed when you sign
          in.
        </p>
        <button disabled={busy || !name.trim()}>
          {busy ? "Saving..." : "Save profile"}
        </button>
      </form>
      <form
        className="profile-section"
        onSubmit={(event) =>
          void save(event, { timezone: zone.trim() }, "Timezone saved.")
        }
      >
        <label htmlFor="timezone">Timezone</label>
        <input
          id="timezone"
          value={zone}
          aria-describedby="timezone-hint"
          onChange={(event) => {
            setZone(event.target.value);
            setSaved("");
          }}
          maxLength={100}
          required
        />
        <p className="hint" id="timezone-hint">
          {me.user.timezone
            ? `Due dates follow ${me.user.timezone}.`
            : "Not confirmed yet."}{" "}
          Use an IANA name such as Europe/Istanbul. Your browser reports{" "}
          {browserTimezone()}.
        </p>
        <button disabled={busy || !zone.trim()}>
          {busy ? "Saving..." : "Save timezone"}
        </button>
      </form>
      {saved && <p role="status">{saved}</p>}
    </section>
  );
}

function Users({
  me,
  onUser,
  onError,
  clearError,
}: {
  me: Me;
  onUser: (user: User) => void;
  onError: (error: unknown) => void;
  clearError: () => void;
}) {
  const [users, setUsers] = useState<User[] | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [attempt, setAttempt] = useState(0);
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    let cancelled = false;
    setFailed(false);
    request<User[]>("/api/v1/users")
      .then((users) => {
        if (!cancelled) setUsers(users);
      })
      .catch((error: unknown) => {
        if (!cancelled) {
          setFailed(true);
          onError(error);
        }
      });
    return () => {
      cancelled = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [attempt]);

  async function update(
    user: User,
    changes: { role?: User["role"]; status?: User["status"] },
  ) {
    clearError();
    setBusy(user.id);
    try {
      const updated = await request<User>(`/api/v1/users/${user.id}`, {
        method: "PATCH",
        csrf: me.csrf_token,
        body: {
          role: changes.role ?? user.role,
          status: changes.status ?? user.status,
        },
      });
      setUsers(
        (users) =>
          users?.map((item) => (item.id === updated.id ? updated : item)) ?? [],
      );
      onUser(updated);
    } catch (error) {
      onError(error);
    } finally {
      setBusy(null);
    }
  }
  return (
    <section className="card">
      <h2>Family users</h2>
      <p className="hint">
        New users sign in once, then wait here for approval. User administration
        does not grant access to their tasks.
      </p>
      {failed ? (
        <button
          onClick={() => {
            clearError();
            setAttempt((n) => n + 1);
          }}
        >
          Retry loading users
        </button>
      ) : users === null ? (
        <p role="status">Loading users...</p>
      ) : (
        <ul className="user-list">
          {users.map((user) => (
            <li key={user.id} aria-label={`User ${user.display_name}`}>
              <div>
                <strong>{user.display_name}</strong>
                <p>{user.email}</p>
                <p className="hint">
                  {user.status} | {user.role}
                </p>
              </div>
              <div className="user-actions">
                <label htmlFor={`role-${user.id}`}>
                  Role for {user.display_name}
                </label>
                <select
                  id={`role-${user.id}`}
                  value={user.role}
                  disabled={busy !== null}
                  onChange={(event) =>
                    void update(user, {
                      role: event.target.value as User["role"],
                    })
                  }
                >
                  <option value="member">Member</option>
                  <option value="admin">Admin</option>
                </select>
                {user.status !== "active" ? (
                  <button
                    disabled={busy !== null}
                    onClick={() => void update(user, { status: "active" })}
                  >
                    {user.status === "pending" ? "Approve" : "Enable"}
                  </button>
                ) : (
                  <button
                    className="secondary"
                    disabled={busy !== null}
                    onClick={() => void update(user, { status: "disabled" })}
                  >
                    Disable
                  </button>
                )}
              </div>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}

createRoot(document.getElementById("root")!).render(<App />);
