// 管理 API の呼び出し。型は web/openapi.json から作る (`pnpm api`)。
import type { QueryClient } from '@tanstack/react-query';
import createFetchClient, { type Middleware } from 'openapi-fetch';
import createClient from 'openapi-react-query';

import type { components, paths } from './schema';

export type Schemas = components['schemas'];
export type ErrorBody = Schemas['ErrorBody'];

// セッションが切れたら、ログインの画面に戻す。MCP の同意の画面 (/connect) は、認可の要求を
// 覚えてからログインさせるゲートウェイの入口 (/oauth/authorize) へ戻す。
const redirectOnUnauthorized: Middleware = {
  onResponse({ response }) {
    const { pathname, search } = window.location;
    if (response.status === 401 && !pathname.startsWith('/login')) {
      window.location.assign(pathname === '/connect' ? `/oauth/authorize${search}` : '/login');
    }
    return response;
  },
};

// 同じオリジンの /api を呼ぶ。絶対 URL にするのは、テスト (Node の fetch) でも同じ書き方で呼べるように。
// fetch は呼ぶときに探す (テストで MSW が差し替えた fetch を使えるように)。
export const fetchClient = createFetchClient<paths>({
  baseUrl: window.location.origin,
  credentials: 'same-origin',
  fetch: (request) => globalThis.fetch(request),
});
fetchClient.use(redirectOnUnauthorized);

export const api = createClient(fetchClient);

// 誤りの応答や例外から、人に見せる言葉を取り出す。
export function errorMessage(error: unknown): string {
  if (error && typeof error === 'object' && 'error' in error) {
    return String((error as ErrorBody).error);
  }
  if (error instanceof Error) {
    return error.message;
  }
  return 'Something went wrong';
}

// あるパスの問い合わせを、引数によらずすべて読み直させる。
export function invalidatePath(queryClient: QueryClient, path: keyof paths): Promise<void> {
  return queryClient.invalidateQueries({ predicate: (query) => query.queryKey[1] === path });
}
