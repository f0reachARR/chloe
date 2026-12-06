import type { QueryClient } from '@tanstack/react-query';

import { api, invalidatePath } from '@/shared/api/client';

export const grantsQuery = () => api.queryOptions('get', '/api/v1/mcp-grants', {});

export const reloadGrants = (queryClient: QueryClient) =>
  invalidatePath(queryClient, '/api/v1/mcp-grants');
