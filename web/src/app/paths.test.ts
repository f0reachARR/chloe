import { describe, expect, it } from 'vitest';

import { appPathPattern, appPaths } from './paths';
import { router } from './router';

describe('appPaths', () => {
  it('lists every route of the web UI', () => {
    const routes = Object.keys(router.routesByPath).map((path) =>
      path.length > 1 ? path.replace(/\/$/, '') : path,
    );
    expect(appPaths.toSorted()).toEqual([...new Set(routes)].toSorted());
  });

  it('matches the paths with a trailing slash or a query, and nothing else', () => {
    const pattern = appPathPattern();
    for (const path of [
      '/',
      '/?x=1',
      '/inbox',
      '/inbox/',
      '/connect?client_id=a',
      '/login?error=e',
      '/login/link?code=c',
    ]) {
      expect({ path, matches: pattern.test(path) }).toEqual({ path, matches: true });
    }
    for (const path of [
      '//',
      '/inboxx',
      '/inbox/x',
      '/oauth/authorize',
      '/mcp',
      '/.well-known/x',
      '/api/v1/me',
      '/nope',
    ]) {
      expect({ path, matches: pattern.test(path) }).toEqual({ path, matches: false });
    }
  });
});
