import { screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';

import type { Schemas } from '@/shared/api/client';
import { http, server } from '@/test/msw';
import { renderWithProviders } from '@/test/render';

import { ConnectionsPage } from './ConnectionsPage';

const grant: Schemas['McpGrantInfo'] = {
  id: 3,
  client_id: 'c-1',
  client_name: 'Claude',
  workspace: 'acme/web',
  created_at: 1792152059,
  last_used_at: null,
};

describe('ConnectionsPage', () => {
  it('lists the chat AIs with access and revokes one', async () => {
    let grants = [grant];
    const deleted: string[] = [];
    server.use(
      http.get('/api/v1/mcp-grants', ({ response }) => response(200).json(grants)),
      http.delete('/api/v1/mcp-grants/{id}', ({ params, response }) => {
        deleted.push(String(params.id));
        grants = [];
        return response(204).empty();
      }),
    );
    renderWithProviders(<ConnectionsPage />);
    const card = await screen.findByLabelText('Connection Claude');
    expect(within(card).getByText('acme/web')).toBeInTheDocument();
    expect(within(card).getByText(/never used/)).toBeInTheDocument();
    await userEvent.click(within(card).getByRole('button', { name: 'Revoke Claude' }));
    const dialog = await screen.findByRole('dialog');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Revoke' }));
    await expect.poll(() => deleted).toEqual(['3']);
    expect(
      await screen.findByText('No chat AI has access to your workspaces.'),
    ).toBeInTheDocument();
  });
});
