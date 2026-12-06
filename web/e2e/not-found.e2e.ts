// Paths the web UI does not have are 404 from the gateway, even once the Service Worker controls
// the page: it must not answer them with the web UI's index.html.
import { expect, test } from './fixtures';

test.use({ allowedConsoleErrors: [/status of 404/] });

test('unknown paths are 404 with the Service Worker in control', async ({ page }) => {
  await page.goto('/');
  await page.evaluate(async () => {
    await navigator.serviceWorker.ready;
  });
  await page.waitForFunction(() => navigator.serviceWorker.controller !== null);
  for (const path of ['/nope', '/.well-known/openid-configuration', '/mcp/']) {
    const response = await page.goto(path);
    expect({ path, status: response?.status() }).toEqual({ path, status: 404 });
  }
  const inbox = await page.goto('/inbox');
  expect(inbox?.status()).toBe(200);
});
