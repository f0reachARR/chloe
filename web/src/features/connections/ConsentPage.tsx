import { Alert, Button, Code, Group, Loader, Select, Text } from '@mantine/core';
import { useQuery } from '@tanstack/react-query';
import { useState } from 'react';

import { AuthCard } from '@/features/auth/AuthCard';
import { api, errorMessage, fetchClient } from '@/shared/api/client';

// The consent page of the MCP server: a chat AI asks for access, and the user picks the one
// workspace it may operate, or denies. `request` is the OAuth authorization request (this page's
// query), which the gateway validated before sending the user here.
export function ConsentPage({ request }: { request: string }) {
  const info = useQuery(
    api.queryOptions('get', '/api/v1/mcp-consent', { params: { query: { request } } }),
  );
  const [workspace, setWorkspace] = useState<string | null>(null);
  const [pending, setPending] = useState<'allow' | 'deny'>();
  const [error, setError] = useState<string>();

  const answer = async (allow: boolean) => {
    setPending(allow ? 'allow' : 'deny');
    setError(undefined);
    const result = await fetchClient.POST('/api/v1/mcp-consent', {
      body: { request, allow, workspace_id: workspace ? Number(workspace) : null },
    });
    if (result.error) {
      setError(errorMessage(result.error));
      setPending(undefined);
      return;
    }
    window.location.assign(result.data.redirect);
  };

  if (info.isPending) {
    return (
      <AuthCard>
        <Group justify="center">
          <Loader />
        </Group>
      </AuthCard>
    );
  }
  if (info.error) {
    return (
      <AuthCard>
        <Alert color="red" title="Cannot connect">
          {errorMessage(info.error)}
        </Alert>
      </AuthCard>
    );
  }
  const { client_id, client_name, redirect_host, workspaces } = info.data;
  return (
    <AuthCard>
      <Text>
        <strong>{client_name ?? `An unnamed client (${client_id})`}</strong> asks to operate a
        workspace&apos;s shell for you.
      </Text>
      <Text size="sm">
        It will be able to run any command in the workspace you choose, read and write its files,
        read what its terminals show, publish its servers to members&apos; browsers, and start its
        VM. It does not see secret values.
      </Text>
      {workspaces.length === 0 ? (
        <Alert color="yellow">You have no workspaces. Create one first.</Alert>
      ) : (
        <Select
          label="Workspace"
          placeholder="Choose a workspace"
          data={workspaces.map((ws) => ({ value: String(ws.id), label: ws.name }))}
          value={workspace}
          onChange={setWorkspace}
          allowDeselect={false}
        />
      )}
      <Text size="sm" c="dimmed">
        After you answer, you go back to <Code>{redirect_host}</Code>. Allow only clients you
        started connecting yourself.
      </Text>
      {error && (
        <Alert color="red" title="Could not answer">
          {error}
        </Alert>
      )}
      <Group grow>
        <Button
          variant="default"
          loading={pending === 'deny'}
          disabled={pending === 'allow'}
          onClick={() => void answer(false)}
        >
          Deny
        </Button>
        <Button
          loading={pending === 'allow'}
          disabled={!workspace || pending === 'deny'}
          onClick={() => void answer(true)}
        >
          Allow
        </Button>
      </Group>
    </AuthCard>
  );
}
