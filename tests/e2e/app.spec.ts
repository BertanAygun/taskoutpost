import {
  expect,
  test,
  type APIRequestContext,
  type BrowserContext,
  type Page,
} from "@playwright/test";
import { createHash, randomBytes, randomUUID } from "node:crypto";

const bootstrapSecret = "local-e2e-bootstrap-secret-at-least-32-bytes";
const appUrl = "http://127.0.0.1:4310";
const timezone = "Europe/Istanbul";
const fixedNow = "2027-03-10T12:00:00Z";
let adminStorage: Awaited<ReturnType<BrowserContext["storageState"]>>;

test.use({ timezoneId: timezone, locale: "en-US" });

async function setClock(request: APIRequestContext, now: string | null) {
  const response = await request.post(`${appUrl}/test/clock`, {
    data: { now },
  });
  expect(response.status()).toBe(204);
}

async function confirmTimezone(page: Page) {
  const prompt = page.getByRole("region", { name: "Confirm your timezone" });
  await expect(prompt).toContainText(timezone);
  await expect(page.getByLabel("What needs doing?")).toHaveCount(0);
  await prompt
    .getByRole("button", { name: `Use ${timezone}`, exact: true })
    .click();
  await expect(prompt).toHaveCount(0);
}

async function previewTask(page: Page, text: string) {
  await page.getByLabel("What needs doing?").fill(text);
  await page.getByRole("button", { name: "Preview", exact: true }).click();
  const preview = page.getByRole("region", { name: "Task preview" });
  await expect(preview).toBeVisible();
  return preview;
}

async function addTask(page: Page, text: string) {
  const preview = await previewTask(page, text);
  await preview
    .getByRole("button", { name: "Confirm task", exact: true })
    .click();
  await expect(preview).toHaveCount(0);
  await expect(page.getByLabel("What needs doing?")).toHaveValue("");
}

async function openTab(page: Page, name: string) {
  await page
    .getByRole("navigation", { name: "Main navigation" })
    .getByRole("button", { name, exact: true })
    .click();
}

function taskItem(page: Page, section: string, title: string) {
  return page
    .getByRole("list", { name: section, exact: true })
    .getByRole("listitem")
    .filter({ has: page.getByText(title, { exact: true }) });
}

async function signIn(page: Page, identity: string, bootstrap = false) {
  await page.goto("/");
  if (bootstrap)
    await page
      .getByLabel("Bootstrap secret", { exact: true })
      .fill(bootstrapSecret);
  await page
    .getByRole("button", { name: "Sign in with Test OIDC", exact: true })
    .click();
  await expect(
    page.getByRole("heading", { name: "Local test identity provider" }),
  ).toBeVisible();
  await page.getByLabel("Test identity", { exact: true }).fill(identity);
  await page.getByRole("button", { name: "Continue", exact: true }).click();
}

test.describe
  .serial("Journeys against the real Rust server and signed OIDC fixture", () => {
  test.beforeEach(async ({ request }) => {
    await setClock(request, fixedNow);
  });

  test("bootstrap, task history, profile, and logout survive a real sign-in", async ({
    page,
  }) => {
    await page.goto("/");
    await page
      .getByLabel("Bootstrap secret", { exact: true })
      .fill("incorrect-secret");
    await page.getByRole("button", { name: "Sign in with Test OIDC" }).click();
    await expect(page.getByRole("alert")).toContainText("bootstrap secret");
    await signIn(page, "admin", true);
    await expect(
      page.getByRole("heading", { name: "Due now", exact: true }),
    ).toBeVisible();
    await confirmTimezone(page);

    let preview = await previewTask(page, "Take the bins out");
    await expect(preview).toContainText("Take the bins out");
    await expect(preview).toContainText("Does not repeat");
    await expect(preview).toContainText("No date was given");
    await expect(preview.locator("time")).toHaveAttribute(
      "datetime",
      "2027-03-10",
    );
    await page.getByLabel("What needs doing?").fill("Take the bins out!");
    await expect(preview).toHaveCount(0);
    preview = await previewTask(page, "Take the bins out");
    await preview.getByRole("button", { name: "Cancel", exact: true }).click();
    await expect(preview).toHaveCount(0);
    await expect(taskItem(page, "Today", "Take the bins out")).toHaveCount(0);

    // A failed confirmation keeps the preview and retries with the same key.
    const keys: string[] = [];
    await page.route("**/api/v1/task-definitions", async (route) => {
      keys.push((await route.request().headerValue("idempotency-key")) ?? "");
      if (keys.length === 1) await route.abort();
      else await route.continue();
    });
    preview = await previewTask(page, "Take the bins out");
    await preview
      .getByRole("button", { name: "Confirm task", exact: true })
      .click();
    await expect(page.getByRole("alert")).toBeVisible();
    await preview
      .getByRole("button", { name: "Confirm task", exact: true })
      .click();
    await expect(preview).toHaveCount(0);
    await page.unroute("**/api/v1/task-definitions");
    expect(keys).toHaveLength(2);
    expect(keys[0]).toMatch(/^[0-9a-f-]{36}$/);
    expect(keys[1]).toBe(keys[0]);

    const task = taskItem(page, "Today", "Take the bins out");
    await expect(task).toHaveCount(1);
    await expect(task.locator("time")).toHaveAttribute(
      "datetime",
      "2027-03-10",
    );
    await task
      .getByRole("button", { name: "Complete Take the bins out", exact: true })
      .click();
    await expect(page.getByRole("status").first()).toContainText(
      "Completed Take the bins out.",
    );
    await expect(page.getByText(/Next:/)).toHaveCount(0);
    await expect(task).toHaveCount(0);
    await openTab(page, "History");
    await expect(
      page.getByRole("heading", { name: "Task history", exact: true }),
    ).toBeVisible();
    await expect(page.getByLabel("What needs doing?")).toHaveCount(0);
    const completed = taskItem(page, "History", "Take the bins out");
    await expect(completed).toContainText("Completed");
    await expect(completed.locator("time").last()).toHaveAttribute(
      "datetime",
      /^2027-03-10T12:00:00(\.000)?Z$/,
    );
    await page.reload();
    await openTab(page, "History");
    await expect(completed.locator("time").last()).toHaveAttribute(
      "datetime",
      /^2027-03-10T12:00:00(\.000)?Z$/,
    );
    await openTab(page, "Today");

    preview = await previewTask(page, "Call the bank tomorrow");
    await expect(preview.locator("time")).toHaveAttribute(
      "datetime",
      "2027-03-11",
    );
    await page.evaluate(async () => {
      const me: { csrf_token: string } = await (
        await fetch("/api/v1/me")
      ).json();
      await fetch("/api/v1/me", {
        method: "PATCH",
        headers: {
          "Content-Type": "application/json",
          "X-CSRF-Token": me.csrf_token,
        },
        body: JSON.stringify({ timezone: "UTC" }),
      });
    });
    await preview
      .getByRole("button", { name: "Confirm task", exact: true })
      .click();
    await expect(page.getByRole("alert")).toContainText(
      "Preview the task again",
    );
    await expect(preview).toHaveCount(0);
    await openTab(page, "Upcoming");
    await expect(
      page.getByRole("heading", { name: "Upcoming tasks", exact: true }),
    ).toBeVisible();
    await expect(taskItem(page, "Upcoming", "Call the bank")).toHaveCount(0);

    await page.getByRole("button", { name: "Profile", exact: true }).click();
    await expect(page.getByLabel("Email", { exact: true })).toHaveValue(
      "admin@example.test",
    );
    await page.getByLabel("Timezone", { exact: true }).fill("Mars/Olympus");
    await page
      .getByRole("button", { name: "Save timezone", exact: true })
      .click();
    await expect(page.getByRole("alert")).toContainText("IANA timezone");
    await page.getByLabel("Timezone", { exact: true }).fill(timezone);
    await page
      .getByRole("button", { name: "Save timezone", exact: true })
      .click();
    await expect(page.getByRole("status")).toContainText("Timezone saved");
    await page.reload();
    await page.getByRole("button", { name: "Profile", exact: true }).click();
    await expect(page.getByLabel("Timezone", { exact: true })).toHaveValue(
      timezone,
    );
    await expect(page.getByText(`Due dates follow ${timezone}.`)).toBeVisible();
    await page.getByLabel("Display name", { exact: true }).fill("Family Admin");
    await page
      .getByRole("button", { name: "Save profile", exact: true })
      .click();
    await expect(page.getByRole("status")).toContainText("Profile saved");
    await page.getByRole("button", { name: "Sign out", exact: true }).click();
    await expect(
      page.getByRole("button", { name: "Sign in with Test OIDC" }),
    ).toBeVisible();
    expect(
      (await page.request.get("/api/v1/occurrences?view=today")).status(),
    ).toBe(401);
    await signIn(page, "admin");
    await expect(
      page.getByText("Signed in as Family Admin", { exact: true }),
    ).toBeVisible();
    adminStorage = await page.context().storageState();
  });

  test("pending users need approval; tasks stay private; disabling revokes sessions", async ({
    browser,
  }) => {
    const admin = await browser.newContext({ storageState: adminStorage });
    const member = await browser.newContext();
    try {
      const adminPage = await admin.newPage();
      const memberPage = await member.newPage();
      await signIn(memberPage, "member");
      await expect(memberPage.getByRole("status")).toContainText(
        "awaiting admin approval",
      );
      expect((await member.request.get("/api/v1/me")).status()).toBe(401);
      await adminPage.goto("/");
      await adminPage
        .getByRole("button", { name: "Users", exact: true })
        .click();
      const user = adminPage.getByRole("listitem", {
        name: "User Member User",
        exact: true,
      });
      await expect(user).toContainText("member@example.test");
      await user.getByRole("button", { name: "Approve", exact: true }).click();
      await expect(user).toContainText("active");
      await signIn(memberPage, "member");
      await expect(
        memberPage.getByRole("heading", { name: "Due now", exact: true }),
      ).toBeVisible();
      await expect(
        memberPage.getByRole("button", { name: "Users", exact: true }),
      ).toHaveCount(0);
      await confirmTimezone(memberPage);
      await addTask(memberPage, "Member private task");
      await expect(
        taskItem(memberPage, "Today", "Member private task"),
      ).toBeVisible();
      expect((await member.request.get("/api/v1/users")).status()).toBe(403);
      await adminPage
        .getByRole("button", { name: "Today", exact: true })
        .click();
      await expect(
        adminPage.getByRole("heading", { name: "Due now", exact: true }),
      ).toBeVisible();
      await expect(
        adminPage.getByText("Member private task", { exact: true }),
      ).toHaveCount(0);
      await adminPage
        .getByRole("button", { name: "Users", exact: true })
        .click();
      await user.getByRole("button", { name: "Disable", exact: true }).click();
      await expect(user).toContainText("disabled");
      expect((await member.request.get("/api/v1/me")).status()).toBe(401);
      await memberPage
        .getByLabel("What needs doing?")
        .fill("No longer allowed");
      await memberPage
        .getByRole("button", { name: "Preview", exact: true })
        .click();
      await expect(
        memberPage.getByRole("button", { name: "Sign in with Test OIDC" }),
      ).toBeVisible();
      const self = adminPage.getByRole("listitem", {
        name: "User Family Admin",
        exact: true,
      });
      await self.getByRole("button", { name: "Disable", exact: true }).click();
      await expect(adminPage.getByRole("alert")).toContainText(
        "last active admin",
      );
    } finally {
      await admin.close();
      await member.close();
    }
  });

  test("a fixed schedule closes a missed day as Not done and adds the next one", async ({
    browser,
    request,
  }) => {
    const context = await browser.newContext({ storageState: adminStorage });
    try {
      const page = await context.newPage();
      await page.goto("/");
      const preview = await previewTask(page, "Water the plants every 3 days");
      await expect(preview).toContainText("Every 3 days");
      const dates = preview.getByRole("list", { name: "Upcoming dates" });
      await expect(dates.locator("time")).toHaveCount(5);
      await expect(dates.locator("time").nth(1)).toHaveAttribute(
        "datetime",
        "2027-03-13",
      );
      await expect(dates).not.toContainText("after the previous one");
      await preview
        .getByRole("button", { name: "Confirm task", exact: true })
        .click();
      const today = taskItem(page, "Today", "Water the plants");
      await expect(today).toContainText("Every 3 days");
      await expect(today.locator("time")).toHaveAttribute(
        "datetime",
        "2027-03-10",
      );
      await openTab(page, "Upcoming");
      await expect(
        page.getByRole("heading", { name: "Upcoming tasks", exact: true }),
      ).toBeVisible();
      await expect(taskItem(page, "Upcoming", "Water the plants")).toHaveCount(
        0,
      );

      await setClock(request, "2027-03-13T12:00:00Z");
      await page.reload();
      await openTab(page, "History");
      const missed = taskItem(page, "History", "Water the plants");
      await expect(missed).toHaveCount(1);
      await expect(missed).toContainText("Not done");
      await expect(missed).not.toContainText("Completed");
      await expect(missed.locator("time").first()).toHaveAttribute(
        "datetime",
        "2027-03-10",
      );
      await openTab(page, "Today");
      await expect(today).toHaveCount(1);
      await expect(today.locator("time")).toHaveAttribute(
        "datetime",
        "2027-03-13",
      );
      await expect(
        today.getByRole("button", {
          name: "Complete Water the plants",
          exact: true,
        }),
      ).toBeVisible();
    } finally {
      await context.close();
    }
  });

  test("a completion-based schedule stays Overdue until completed, then shows the next date", async ({
    browser,
    request,
  }) => {
    const context = await browser.newContext({ storageState: adminStorage });
    try {
      const page = await context.newPage();
      await page.goto("/");
      const preview = await previewTask(page, "Stretch every! 2 days");
      await expect(preview).toContainText("Every! 2 days (after completion)");
      const dates = preview.getByRole("list", { name: "Upcoming dates" });
      await expect(dates.getByRole("listitem").first()).not.toContainText(
        "after the previous one",
      );
      await expect(dates.getByRole("listitem").nth(1)).toContainText(
        "after the previous one is completed",
      );
      await preview
        .getByRole("button", { name: "Confirm task", exact: true })
        .click();
      await expect(taskItem(page, "Today", "Stretch")).toBeVisible();

      await setClock(request, "2027-03-12T12:00:00Z");
      await page.reload();
      const overdue = taskItem(page, "Overdue", "Stretch");
      await expect(overdue.locator("time")).toHaveAttribute(
        "datetime",
        "2027-03-10",
      );
      await expect(taskItem(page, "Today", "Stretch")).toHaveCount(0);
      await openTab(page, "History");
      await expect(
        page.getByRole("heading", { name: "Task history", exact: true }),
      ).toBeVisible();
      await expect(taskItem(page, "History", "Stretch")).toHaveCount(0);
      await openTab(page, "Today");
      await overdue
        .getByRole("button", { name: "Complete Stretch", exact: true })
        .click();
      const status = page.getByRole("status").first();
      await expect(status).toContainText("Completed Stretch. Next:");
      await expect(status.locator("time")).toHaveAttribute(
        "datetime",
        "2027-03-14",
      );
      await expect(overdue).toHaveCount(0);
      await openTab(page, "Upcoming");
      const next = taskItem(page, "Upcoming", "Stretch");
      await expect(next.locator("time")).toHaveAttribute(
        "datetime",
        "2027-03-14",
      );
      await expect(next.getByRole("button")).toHaveCount(0);
      await openTab(page, "History");
      await expect(taskItem(page, "History", "Stretch")).toContainText(
        "Completed",
      );
    } finally {
      await context.close();
    }
  });

  test("hashtags tag tasks, filter every tab, and open the Tags tab", async ({
    browser,
  }) => {
    const context = await browser.newContext({ storageState: adminStorage });
    try {
      const page = await context.newPage();
      await page.goto("/");
      await openTab(page, "Tags");
      await expect(
        page.getByText("No tags yet.", { exact: false }),
      ).toBeVisible();
      await openTab(page, "Today");
      await expect(page.getByLabel("Tag", { exact: true })).toHaveCount(0);

      const preview = await previewTask(
        page,
        "Water plant every day #home #Garden",
      );
      await expect(
        preview.getByText("Water plant", { exact: true }),
      ).toBeVisible();
      await expect(
        preview.getByText("#garden #home", { exact: true }),
      ).toBeVisible();
      await preview
        .getByRole("button", { name: "Confirm task", exact: true })
        .click();
      await expect(preview).toHaveCount(0);
      const untagged = await previewTask(page, "Read a book");
      await expect(untagged.getByText("None", { exact: true })).toBeVisible();
      await untagged
        .getByRole("button", { name: "Confirm task", exact: true })
        .click();
      await expect(untagged).toHaveCount(0);
      await addTask(page, "Pay invoice #42 tomorrow #home");

      const water = taskItem(page, "Today", "Water plant");
      await expect(
        water.getByRole("button", { name: "Show tasks tagged home" }),
      ).toHaveText("#home");
      await expect(taskItem(page, "Today", "Read a book")).toBeVisible();
      const filter = page.getByLabel("Tag", { exact: true });
      await expect(
        filter.locator("option", { hasText: "#home (2)" }),
      ).toHaveCount(1);
      await filter.focus();
      await filter.selectOption("home");
      await expect(taskItem(page, "Today", "Read a book")).toHaveCount(0);
      await expect(filter).toBeFocused();
      await expect(water).toBeVisible();

      await openTab(page, "Upcoming");
      await expect(filter).toHaveValue("home");
      await expect(taskItem(page, "Upcoming", "Pay invoice #42")).toBeVisible();
      await expect(taskItem(page, "Upcoming", "Stretch")).toHaveCount(0);
      await filter.selectOption("");
      await expect(taskItem(page, "Upcoming", "Stretch")).toBeVisible();

      await openTab(page, "Today");
      await water
        .getByRole("button", { name: "Complete Water plant", exact: true })
        .click();
      await expect(page.getByRole("status").first()).toContainText(
        "Completed Water plant.",
      );
      await openTab(page, "History");
      await filter.selectOption("garden");
      await expect(taskItem(page, "History", "Water plant")).toContainText(
        "Completed",
      );
      await expect(taskItem(page, "History", "Take the bins out")).toHaveCount(
        0,
      );

      await taskItem(page, "History", "Water plant")
        .getByRole("button", { name: "Show tasks tagged home" })
        .click();
      await expect(
        page.getByRole("heading", { name: "Tasks by tag", exact: true }),
      ).toBeVisible();
      await expect(filter).toHaveValue("home");
      await expect(
        page.getByText("Nothing overdue.", { exact: true }),
      ).toBeVisible();
      await expect(taskItem(page, "Today", "Water plant")).toHaveCount(0);
      await expect(taskItem(page, "Upcoming", "Pay invoice #42")).toBeVisible();
      await expect(taskItem(page, "Upcoming", "Read a book")).toHaveCount(0);

      await page.reload();
      await openTab(page, "Tags");
      await expect(
        page.getByText(
          "Choose a tag to see its overdue, today, and upcoming tasks.",
        ),
      ).toBeVisible();
      await expect(page.getByLabel("Tag", { exact: true })).toHaveValue("");
    } finally {
      await context.close();
    }
  });

  for (const reason of [
    "nonce",
    "issuer",
    "audience",
    "expiry",
    "signature",
    "email",
  ]) {
    test(`rejects invalid OIDC ${reason} without creating a session`, async ({
      page,
    }) => {
      await signIn(page, `bad-${reason}`);
      await expect(page.getByRole("alert")).toContainText("Sign-in failed");
      expect((await page.request.get("/api/v1/me")).status()).toBe(401);
    });
  }

  test("accepts a provider signing-key rotation without restarting", async ({
    page,
  }) => {
    await signIn(page, "rotated-key");
    await expect(page.getByRole("status")).toContainText(
      "awaiting admin approval",
    );
    expect((await page.request.get("/api/v1/me")).status()).toBe(401);
  });

  test("callback replay fails and the mobile UI safely renders task text", async ({
    browser,
  }) => {
    const context = await browser.newContext({
      viewport: { width: 390, height: 844 },
    });
    try {
      const page = await context.newPage();
      let callback = "";
      page.on("request", (request) => {
        if (new URL(request.url()).pathname === "/auth/callback")
          callback = request.url();
      });
      await signIn(page, "admin");
      await expect(
        page.getByRole("heading", { name: "Due now", exact: true }),
      ).toBeVisible();
      expect(callback).not.toBe("");
      expect(
        (await context.request.get(callback, { maxRedirects: 0 })).status(),
      ).toBe(401);
      const title = '<img src=x onerror="alert(1)"> is just task text';
      await page.getByLabel("What needs doing?").fill(title);
      await page.getByLabel("What needs doing?").press("Enter");
      const preview = page.getByRole("region", { name: "Task preview" });
      await expect(preview.getByText(title, { exact: true })).toBeVisible();
      await expect(page.locator("main img")).toHaveCount(0);
      expect(
        await page.evaluate(
          () => document.documentElement.scrollWidth <= window.innerWidth,
        ),
      ).toBe(true);
      await preview
        .getByRole("button", { name: "Confirm task", exact: true })
        .click();
      await expect(taskItem(page, "Today", title)).toBeVisible();
      await expect(page.locator("main img")).toHaveCount(0);
      expect(
        await page.evaluate(
          () => document.documentElement.scrollWidth <= window.innerWidth,
        ),
      ).toBe(true);
    } finally {
      await context.close();
    }
  });

  test("native system-browser sign-in requires explicit approval before issuing a private app session", async ({
    page,
    playwright,
  }) => {
    const native = await playwright.request.newContext({
      baseURL: "http://127.0.0.1:4310",
    });
    try {
      const verifier = randomBytes(32).toString("base64url");
      const start = await native.post("/api/v1/native/start", {
        data: {
          platform: "android",
          code_challenge: createHash("sha256")
            .update(verifier)
            .digest("base64url"),
        },
      });
      expect(start.status()).toBe(201);
      const flow: {
        request_id: string;
        verification_uri: string;
        verification_code: string;
      } = await start.json();
      const exchange = { request_id: flow.request_id, code_verifier: verifier };
      expect(
        (
          await native.post("/api/v1/native/token", { data: exchange })
        ).status(),
      ).toBe(202);
      await page.goto(flow.verification_uri);
      await expect(
        page.getByRole("region", { name: "App sign-in approval" }),
      ).toContainText(flow.verification_code);
      await page
        .getByRole("button", { name: "Sign in with Test OIDC", exact: true })
        .click();
      await page.getByLabel("Test identity", { exact: true }).fill("admin");
      await page.getByRole("button", { name: "Continue", exact: true }).click();
      const approve = page.getByRole("button", {
        name: "Approve Android sign-in as Family Admin",
        exact: true,
      });
      await expect(approve).toBeVisible();
      expect(
        (
          await native.post("/api/v1/native/token", { data: exchange })
        ).status(),
      ).toBe(202);
      await approve.click();
      await expect(
        page.getByRole("region", { name: "App sign-in approval" }),
      ).toContainText("You can return");
      const redeemed = await native.post("/api/v1/native/token", {
        data: exchange,
      });
      expect(redeemed.status()).toBe(200);
      const credential: { token: string } = await redeemed.json();
      expect(
        (
          await native.post("/api/v1/native/token", { data: exchange })
        ).status(),
      ).toBe(401);
      const headers = { Authorization: `Bearer ${credential.token}` };
      const definition = {
        title: "Native browser-approved task",
        due_date: "2027-03-10",
        timezone,
        recurrence: null,
      };
      const key = randomUUID();
      const task = await native.post("/api/v1/task-definitions", {
        headers: { ...headers, "Idempotency-Key": key },
        data: definition,
      });
      expect(task.status()).toBe(201);
      const created: { occurrence: { id: string } } = await task.json();
      expect(
        (
          await native.post(
            `/api/v1/occurrences/${created.occurrence.id}/complete`,
            { headers },
          )
        ).status(),
      ).toBe(200);
      expect((await native.post("/auth/logout", { headers })).status()).toBe(
        204,
      );
      expect((await native.get("/api/v1/me", { headers })).status()).toBe(401);
      expect((await page.request.get("/api/v1/me")).status()).toBe(200);
    } finally {
      await native.dispose();
    }
  });
});
