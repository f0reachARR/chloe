// A chat AI connecting through the MCP server: the client registers, the user picks a workspace
// on the consent page and allows it, the browser goes back to the client with a code, and the
// connection shows up in Connections, where the user revokes it.
import { createHash, randomBytes } from 'node:crypto';

import { expect, test } from './fixtures';

const redirectUri = 'http://127.0.0.1:9/callback';

// The redirect goes to a client that is not listening.
test.use({ allowedConsoleErrors: [/ERR_CONNECTION_REFUSED/] });

test('allows a chat AI for one workspace and revokes it', async ({ page }, testInfo) => {
  const name = `e2e-${testInfo.project.name}-${Date.now()}`;
  const registered = await page.request.post('/oauth/register', {
    data: {
      redirect_uris: [redirectUri],
      token_endpoint_auth_method: 'none',
      grant_types: ['authorization_code', 'refresh_token'],
      response_types: ['code'],
      client_name: name,
      scope: 'shell',
    },
  });
  expect(registered.status()).toBe(201);
  const { client_id: clientId } = (await registered.json()) as { client_id: string };

  const verifier = randomBytes(32).toString('base64url');
  const challenge = createHash('sha256').update(verifier).digest('base64url');
  const query = new URLSearchParams({
    response_type: 'code',
    client_id: clientId,
    redirect_uri: redirectUri,
    scope: 'shell',
    state: 'e2e',
    code_challenge: challenge,
    code_challenge_method: 'S256',
  });
  // Someone who uses the web UI has its Service Worker installed; it must leave `/oauth` to the
  // gateway instead of answering with the web UI's index.html.
  await page.goto('/');
  await page.evaluate(async () => {
    await navigator.serviceWorker.ready;
  });
  await page.waitForFunction(() => navigator.serviceWorker.controller !== null);
  // The gateway validates the request and sends the signed-in user to the consent page.
  await page.goto(`/oauth/authorize?${query.toString()}`);
  await page.waitForURL((url) => url.pathname === '/connect');
  await expect(page.getByText(name)).toBeVisible();
  await page.getByLabel('Workspace').first().click();
  await page.getByRole('option', { name: 'acme/proj', exact: true }).click();
  const callback = page.waitForRequest((request) => request.url().startsWith(redirectUri));
  await page.getByRole('button', { name: 'Allow' }).click();
  const url = new URL((await callback).url());
  expect(url.searchParams.get('code')).toBeTruthy();
  expect(url.searchParams.get('state')).toBe('e2e');

  // A new page: this one is still failing to load the client's callback.
  const connections = await page.context().newPage();
  await connections.goto('/connections');
  const card = connections.getByLabel(`Connection ${name}`);
  await expect(card).toBeVisible();
  await expect(card.getByText('acme/proj')).toBeVisible();
  await card.getByRole('button', { name: `Revoke ${name}` }).click();
  await connections.getByRole('dialog').getByRole('button', { name: 'Revoke' }).click();
  await expect(card).toBeHidden();
});
