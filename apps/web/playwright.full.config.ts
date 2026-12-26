import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { defineConfig, devices } from "@playwright/test";

/**
 * End-to-end journeys against the real stack: the Rust API, a real
 * PostgreSQL database, and the built web app.
 *
 * Kept separate from `playwright.config.ts` so the fast UI checks do not
 * need a database, and so these tests can assume a *fresh* deployment —
 * the first screen is first-run setup. `make e2e-full` recreates the
 * database before running them.
 */
const webPort = Number(process.env.PLAYWRIGHT_WEB_PORT ?? 3101);
const apiPort = Number(process.env.PLAYWRIGHT_API_PORT ?? 8081);
// A stand-in remote model, so asking is exercised without a real key.
const fakeRemotePort = Number(process.env.FAKE_REMOTE_AI_PORT ?? 8091);
// `localhost` rather than an IP: WebAuthn binds credentials to a domain,
// and an IP address is not a valid relying-party id.
// The API is the door, as deployed: pages reach the browser through it.
const baseURL = `http://localhost:${apiPort}`;
const apiOrigin = `http://127.0.0.1:${apiPort}`;

// Stands in for the second disk, which has to be there already.
const backupRoot = join(__dirname, ".playwright-backup");
mkdirSync(backupRoot, { recursive: true });

const databaseUrl =
  process.env.HOMECLOUD_E2E_DATABASE_URL ??
  "postgres://homecloud:homecloud@127.0.0.1:5432/homecloud_e2e";

export default defineConfig({
  testDir: "./e2e-full",
  fullyParallel: false,
  // The journeys share one deployment, so they run in order in one worker.
  workers: 1,
  forbidOnly: Boolean(process.env.CI),
  retries: 0,
  reporter: process.env.CI ? [["html", { open: "never" }], ["list"]] : "list",
  use: {
    baseURL,
    trace: "on-first-retry",
  },
  projects: [
    { name: "desktop-chromium", use: { ...devices["Desktop Chrome"] } },
  ],
  webServer: [
    {
      command: "node e2e-full/fake-remote-ai.mjs",
      url: `http://127.0.0.1:${fakeRemotePort}/`,
      reuseExistingServer: false,
      env: { FAKE_REMOTE_AI_PORT: String(fakeRemotePort) },
    },
    {
      command: "cargo run --quiet --bin homecloud-api",
      cwd: "../..",
      url: `${apiOrigin}/health/ready`,
      reuseExistingServer: false,
      timeout: 300_000,
      stdout: "pipe",
      stderr: "pipe",
      env: {
        HOMECLOUD_DATABASE_URL: databaseUrl,
        HOMECLOUD_LISTEN_ADDR: `127.0.0.1:${apiPort}`,
        HOMECLOUD_STORAGE_ROOT: "./apps/web/.playwright-library",
        HOMECLOUD_BACKUP_ROOT: backupRoot,
        // Passkeys are bound to an origin, so the journeys need the one
        // the browser actually visits.
        HOMECLOUD_PUBLIC_ORIGIN: baseURL,
        HOMECLOUD_WEB_ORIGIN: `http://127.0.0.1:${webPort}`,
        HOMECLOUD_REMOTE_AI_PROVIDER: "anthropic",
        HOMECLOUD_REMOTE_AI_URL: `http://127.0.0.1:${fakeRemotePort}`,
        HOMECLOUD_REMOTE_AI_KEY: "sk-journey-test-key",
        RUST_LOG: "warn,homecloud_api=info",
      },
    },
    {
      command: `pnpm build && pnpm exec next start --port ${webPort}`,
      url: `http://127.0.0.1:${webPort}`,
      reuseExistingServer: false,
      timeout: 300_000,
      env: { HOMECLOUD_API_ORIGIN: apiOrigin },
    },
  ],
});
