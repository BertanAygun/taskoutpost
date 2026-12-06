import { useEffect, useState, type FormEvent } from "react";
import { createRoot } from "react-dom/client";
import {
  ApiError,
  errorMessage,
  request,
  type Me,
  type Status,
  type Task,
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

function Workspace({ me, setMe, onError, clearError }: WorkspaceProps) {
  const [tab, setTab] = useState<"tasks" | "profile" | "users">("tasks");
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
  return (
    <>
      <nav aria-label="Main navigation">
        <button
          aria-current={tab === "tasks" ? "page" : undefined}
          onClick={() => {
            clearError();
            setTab("tasks");
          }}
        >
          Tasks
        </button>
        <button
          aria-current={tab === "profile" ? "page" : undefined}
          onClick={() => {
            clearError();
            setTab("profile");
          }}
        >
          Profile
        </button>
        {me.user.role === "admin" && (
          <button
            aria-current={tab === "users" ? "page" : undefined}
            onClick={() => {
              clearError();
              setTab("users");
            }}
          >
            Users
          </button>
        )}
        <button
          className="signout"
          onClick={() => void signOut()}
          disabled={busy}
        >
          Sign out
        </button>
      </nav>
      {tab === "tasks" ? (
        <TaskList
          csrf={me.csrf_token}
          onError={onError}
          clearError={clearError}
        />
      ) : tab === "profile" ? (
        <Profile
          me={me}
          onUser={(user) => setMe({ ...me, user })}
          onError={onError}
          clearError={clearError}
        />
      ) : me.user.role === "admin" ? (
        <Users
          me={me}
          onUser={(user) => {
            if (user.id === me.user.id) {
              if (user.status !== "active") setMe(null);
              else {
                setMe({ ...me, user });
                if (user.role !== "admin") setTab("tasks");
              }
            }
          }}
          onError={onError}
          clearError={clearError}
        />
      ) : null}
    </>
  );
}

function TaskList({
  csrf,
  onError,
  clearError,
}: {
  csrf: string;
  onError: (error: unknown) => void;
  clearError: () => void;
}) {
  const [tasks, setTasks] = useState<Task[] | null>(null);
  const [title, setTitle] = useState("");
  const [busy, setBusy] = useState(false);
  const [completing, setCompleting] = useState<string | null>(null);
  const [loadError, setLoadError] = useState(false);
  const [attempt, setAttempt] = useState(0);
  useEffect(() => {
    let cancelled = false;
    setLoadError(false);
    request<Task[]>("/api/v1/tasks")
      .then((tasks) => {
        if (!cancelled) setTasks(tasks);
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
    // The callback only reports errors; retry and mount drive data loading.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [attempt]);

  async function add(event: FormEvent) {
    event.preventDefault();
    clearError();
    setBusy(true);
    try {
      const task = await request<Task>("/api/v1/tasks", {
        method: "POST",
        csrf,
        body: { title },
      });
      setTasks((tasks) => [task, ...(tasks ?? [])]);
      setTitle("");
    } catch (error) {
      onError(error);
    } finally {
      setBusy(false);
    }
  }
  async function complete(task: Task) {
    clearError();
    setCompleting(task.id);
    try {
      const updated = await request<Task>(`/api/v1/tasks/${task.id}/complete`, {
        method: "POST",
        csrf,
      });
      setTasks(
        (tasks) =>
          tasks?.map((item) => (item.id === task.id ? updated : item)) ?? [],
      );
    } catch (error) {
      onError(error);
    } finally {
      setCompleting(null);
    }
  }
  return (
    <section className="card">
      <h2>Tasks</h2>
      {loadError ? (
        <button
          onClick={() => {
            clearError();
            setAttempt((n) => n + 1);
          }}
        >
          Retry loading tasks
        </button>
      ) : tasks === null ? (
        <p role="status">Loading tasks...</p>
      ) : (
        <>
          <form className="task-form" onSubmit={(event) => void add(event)}>
            <div>
              <label htmlFor="task-title">What needs doing?</label>
              <input
                id="task-title"
                value={title}
                maxLength={500}
                required
                onChange={(event) => setTitle(event.target.value)}
                placeholder="Add a task"
              />
            </div>
            <button disabled={busy || !title.trim()}>
              {busy ? "Adding..." : "Add task"}
            </button>
          </form>
          <h3>
            To do{" "}
            <span className="count">
              {tasks.filter((task) => !task.completed_at).length}
            </span>
          </h3>
          {tasks.every((task) => task.completed_at) && (
            <p className="hint">Nothing to do yet. Add a task above.</p>
          )}
          <ul className="task-list" aria-label="To do">
            {tasks
              .filter((task) => !task.completed_at)
              .map((task) => (
                <li key={task.id}>
                  <div>
                    <strong>{task.title}</strong>
                    <p className="hint">
                      Created <DateTime value={task.created_at} />
                    </p>
                  </div>
                  <button
                    className="secondary"
                    aria-label={`Complete ${task.title}`}
                    disabled={completing !== null}
                    onClick={() => void complete(task)}
                  >
                    {completing === task.id ? "Completing..." : "Complete"}
                  </button>
                </li>
              ))}
          </ul>
          <h3>Completed</h3>
          {tasks.every((task) => !task.completed_at) && (
            <p className="hint">Completed tasks will stay here.</p>
          )}
          <ul className="task-list completed" aria-label="Completed">
            {tasks
              .filter((task) => task.completed_at)
              .map((task) => (
                <li key={task.id}>
                  <div>
                    <strong>{task.title}</strong>
                    <p className="hint">
                      Created <DateTime value={task.created_at} /> | Completed{" "}
                      <DateTime value={task.completed_at!} />
                    </p>
                  </div>
                </li>
              ))}
          </ul>
        </>
      )}
    </section>
  );
}

function DateTime({ value }: { value: string }) {
  return <time dateTime={value}>{new Date(value).toLocaleString()}</time>;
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
  const [busy, setBusy] = useState(false);
  const [saved, setSaved] = useState(false);
  async function save(event: FormEvent) {
    event.preventDefault();
    clearError();
    setSaved(false);
    setBusy(true);
    try {
      const user = await request<User>("/api/v1/me", {
        method: "PATCH",
        csrf: me.csrf_token,
        body: { display_name: name },
      });
      onUser(user);
      setSaved(true);
    } catch (error) {
      onError(error);
    } finally {
      setBusy(false);
    }
  }
  return (
    <section className="card narrow">
      <h2>Your profile</h2>
      <form onSubmit={(event) => void save(event)}>
        <label htmlFor="display-name">Display name</label>
        <input
          id="display-name"
          value={name}
          onChange={(event) => {
            setName(event.target.value);
            setSaved(false);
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
        {saved && <p role="status">Profile saved.</p>}
      </form>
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
