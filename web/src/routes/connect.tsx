import { createFileRoute } from '@tanstack/react-router';

import { ConsentPage } from '@/features/connections';

// The MCP server's consent page. The gateway's /oauth/authorize sends the user here with the
// authorization request as the query, read as it is (parsing it would change its values).
export const Route = createFileRoute('/connect')({
  component: function Connect() {
    return <ConsentPage request={window.location.search.replace(/^\?/, '')} />;
  },
});
