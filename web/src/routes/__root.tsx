import type { QueryClient } from '@tanstack/react-query';
import { Outlet, createRootRouteWithContext } from '@tanstack/react-router';

import { NotFoundPage } from '@/shared/ui/NotFoundPage';

export interface RouterContext {
  queryClient: QueryClient;
}

export const Route = createRootRouteWithContext<RouterContext>()({
  component: Outlet,
  // 知らないパスは 404 の画面にする (ゲートウェイも、知らないパスには画面ではなく 404 を返す)。
  notFoundComponent: NotFoundPage,
});
