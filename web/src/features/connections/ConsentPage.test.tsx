import { screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';

import { http, server } from '@/test/msw';
import { renderWithProviders } from '@/test/render';

import { ConsentPage } from './ConsentPage';

const request = 'response_type=code&client_id=c-1&state=s';

function fakeApi() {
  const answers: unknown[] = [];
  server.use(
    http.get('/api/v1/mcp-consent', ({ query, response }) => {
      expect(query.get('request')).toBe(request);
      return response(200).json({
        client_id: 'c-1',
        client_name: 'Claude',
        redirect_host: 'claude.ai',
        workspaces: [
          { id: 4, name: 'default' },
          { id: 7, name: 'acme/web' },
        ],
      });
    }),
    http.post('/api/v1/mcp-consent', async ({ request: r, response }) => {
      answers.push(await r.json());
      return response(200).json({ redirect: 'https://claude.ai/cb?code=x&state=s' });
    }),
  );
  return answers;
}

describe('ConsentPage', () => {
  const assign = vi.fn<(url: string) => void>();
  afterEach(() => assign.mockReset());

  it('allows the chosen workspace and goes back to the client', async () => {
    vi.stubGlobal('location', { ...window.location, assign });
    const answers = fakeApi();
    renderWithProviders(<ConsentPage request={request} />);
    expect(await screen.findByText('Claude')).toBeInTheDocument();
    expect(screen.getByText('claude.ai')).toBeInTheDocument();
    const allow = screen.getByRole('button', { name: 'Allow' });
    expect(allow).toBeDisabled();
    await userEvent.click(screen.getAllByLabelText('Workspace')[0]);
    await userEvent.click(await screen.findByRole('option', { name: 'acme/web' }));
    await userEvent.click(allow);
    await expect.poll(() => answers).toEqual([{ request, allow: true, workspace_id: 7 }]);
    await expect.poll(() => assign.mock.calls).toEqual([['https://claude.ai/cb?code=x&state=s']]);
    vi.unstubAllGlobals();
  });

  it('denies without a workspace', async () => {
    vi.stubGlobal('location', { ...window.location, assign });
    const answers = fakeApi();
    renderWithProviders(<ConsentPage request={request} />);
    await userEvent.click(await screen.findByRole('button', { name: 'Deny' }));
    await expect.poll(() => answers).toEqual([{ request, allow: false, workspace_id: null }]);
    vi.unstubAllGlobals();
  });
});
