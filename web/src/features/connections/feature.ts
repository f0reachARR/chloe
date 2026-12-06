import { IconPlugConnected } from '@tabler/icons-react';

import type { Feature } from '@/shared/feature';

import { reloadGrants } from './api';

export const connectionsFeature: Feature = {
  name: 'connections',
  nav: [{ to: '/connections', label: 'Connections', icon: IconPlugConnected }],
  events: {
    resync: (_, { queryClient }) => void reloadGrants(queryClient),
  },
};
