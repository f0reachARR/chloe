import { Button, Card, Code, Group, Modal, Stack, Text } from '@mantine/core';
import { notifications } from '@mantine/notifications';
import { IconTrash } from '@tabler/icons-react';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import { useState } from 'react';

import { type Schemas, api, errorMessage } from '@/shared/api/client';
import { relativeTime } from '@/shared/lib/time';
import { QueryState } from '@/shared/ui/QueryState';
import { Toolbar } from '@/shared/ui/Toolbar';

import { grantsQuery, reloadGrants } from './api';

type Grant = Schemas['McpGrantInfo'];

// Chat AIs (MCP clients) the user allowed to operate a workspace, and revoking them.
export function ConnectionsPage() {
  const queryClient = useQueryClient();
  const grants = useQuery(grantsQuery());
  const list = grants.data ?? [];
  return (
    <Stack>
      <Toolbar reloading={grants.isFetching} onReload={() => void reloadGrants(queryClient)}>
        <Text size="sm" c="dimmed">
          Chat AIs connect to <Code>{`${window.location.origin}/mcp`}</Code> and get access to the
          one workspace you choose.
        </Text>
      </Toolbar>
      <QueryState
        pending={grants.isPending}
        error={grants.error}
        empty={list.length === 0}
        emptyText="No chat AI has access to your workspaces."
      />
      {list.map((grant) => (
        <GrantCard key={grant.id} grant={grant} />
      ))}
    </Stack>
  );
}

function GrantCard({ grant }: { grant: Grant }) {
  const queryClient = useQueryClient();
  const [confirming, setConfirming] = useState(false);
  const name = grant.client_name ?? grant.client_id;
  const revoke = api.useMutation('delete', '/api/v1/mcp-grants/{id}', {
    onSuccess: () => notifications.show({ color: 'teal', message: `Revoked ${name}` }),
    onError: (error) =>
      notifications.show({ color: 'red', title: 'Could not revoke', message: errorMessage(error) }),
    onSettled: () => {
      setConfirming(false);
      void reloadGrants(queryClient);
    },
  });
  return (
    <Card withBorder padding="md" aria-label={`Connection ${name}`}>
      <Group justify="space-between" wrap="nowrap" align="flex-start">
        <Stack gap={4}>
          <Text fw={600}>{name}</Text>
          <Text size="sm">
            Workspace <Code>{grant.workspace}</Code>
          </Text>
          <Text size="xs" c="dimmed">
            Allowed {relativeTime(grant.created_at)} ·{' '}
            {grant.last_used_at ? `last used ${relativeTime(grant.last_used_at)}` : 'never used'}
          </Text>
        </Stack>
        <Button
          size="compact-sm"
          variant="default"
          color="red"
          leftSection={<IconTrash size={14} />}
          onClick={() => setConfirming(true)}
          aria-label={`Revoke ${name}`}
        >
          Revoke
        </Button>
      </Group>
      <Modal opened={confirming} onClose={() => setConfirming(false)} title={`Revoke ${name}?`}>
        <Stack>
          <Text size="sm">
            It can no longer operate <Code>{grant.workspace}</Code>. Sessions and commands it
            started keep running until they end or the workspace stops.
          </Text>
          <Group justify="flex-end">
            <Button variant="default" onClick={() => setConfirming(false)}>
              Cancel
            </Button>
            <Button
              color="red"
              loading={revoke.isPending}
              onClick={() => revoke.mutate({ params: { path: { id: grant.id } } })}
            >
              Revoke
            </Button>
          </Group>
        </Stack>
      </Modal>
    </Card>
  );
}
