import { expect, test, type BrowserContext, type Page } from "@playwright/test";
import { createHash, randomBytes } from "node:crypto";

const bootstrapSecret = "local-e2e-bootstrap-secret-at-least-32-bytes";
let adminStorage: Awaited<ReturnType<BrowserContext["storageState"]>>;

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
  .serial("First-version journeys against the real Rust server and signed OIDC fixture", () => {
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
      page.getByRole("heading", { name: "Tasks", exact: true }),
    ).toBeVisible();
    await page.getByLabel("What needs doing?").fill("Take the bins out");
    await page.getByRole("button", { name: "Add task", exact: true }).click();
    const task = page
      .getByRole("list", { name: "To do", exact: true })
      .getByRole("listitem")
      .filter({ hasText: "Take the bins out" });
    await expect(task.locator("time")).toHaveAttribute("datetime", /Z$/);
    const created = await task.locator("time").getAttribute("datetime");
    await task
      .getByRole("button", { name: "Complete Take the bins out", exact: true })
      .click();
    const completed = page
      .getByRole("list", { name: "Completed", exact: true })
      .getByRole("listitem")
      .filter({ hasText: "Take the bins out" });
    await expect(completed.locator("time")).toHaveCount(2);
    await expect(completed.locator("time").first()).toHaveAttribute(
      "datetime",
      created!,
    );
    const completion = await completed
      .locator("time")
      .last()
      .getAttribute("datetime");
    await page.reload();
    await expect(completed.locator("time").last()).toHaveAttribute(
      "datetime",
      completion!,
    );
    await page.getByRole("button", { name: "Profile", exact: true }).click();
    await expect(page.getByLabel("Email", { exact: true })).toHaveValue(
      "admin@example.test",
    );
    await page.getByLabel("Display name", { exact: true }).fill("Family Admin");
    await page
      .getByRole("button", { name: "Save profile", exact: true })
      .click();
    await expect(page.getByRole("status")).toContainText("Profile saved");
    await page.getByRole("button", { name: "Sign out", exact: true }).click();
    await expect(
      page.getByRole("button", { name: "Sign in with Test OIDC" }),
    ).toBeVisible();
    expect((await page.request.get("/api/v1/tasks")).status()).toBe(401);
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
        memberPage.getByRole("heading", { name: "Tasks", exact: true }),
      ).toBeVisible();
      await expect(
        memberPage.getByRole("button", { name: "Users", exact: true }),
      ).toHaveCount(0);
      await memberPage
        .getByLabel("What needs doing?")
        .fill("Member private task");
      await memberPage
        .getByRole("button", { name: "Add task", exact: true })
        .click();
      await expect(
        memberPage.getByText("Member private task", { exact: true }),
      ).toBeVisible();
      expect((await member.request.get("/api/v1/users")).status()).toBe(403);
      await adminPage
        .getByRole("button", { name: "Tasks", exact: true })
        .click();
      await expect(
        adminPage.getByRole("heading", { name: "Tasks", exact: true }),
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
        .getByRole("button", { name: "Add task", exact: true })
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
        page.getByRole("heading", { name: "Tasks", exact: true }),
      ).toBeVisible();
      expect(callback).not.toBe("");
      expect(
        (await context.request.get(callback, { maxRedirects: 0 })).status(),
      ).toBe(401);
      const title = '<img src=x onerror="alert(1)"> is just task text';
      await page.getByLabel("What needs doing?").fill(title);
      await page.getByLabel("What needs doing?").press("Enter");
      await expect(page.getByText(title, { exact: true })).toBeVisible();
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
      const task = await native.post("/api/v1/tasks", {
        headers,
        data: { title: "Native browser-approved task" },
      });
      expect(task.status()).toBe(201);
      const created: { id: string } = await task.json();
      expect(
        (
          await native.post(`/api/v1/tasks/${created.id}/complete`, { headers })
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
