import { createFileRoute } from '@tanstack/react-router';

import { ConnectionsPage } from '@/features/connections';

// Chat AIs (MCP clients) with access to the user's workspaces.
export const Route = createFileRoute('/_app/connections')({
  component: ConnectionsPage,
});
