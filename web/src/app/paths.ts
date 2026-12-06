// The paths the web UI answers. The Service Worker opens only these with index.html, and the build
// writes them to app-paths.json so that the gateway does the same; any other path is the
// gateway's to answer, and a 404 if it has nothing there. A test checks this against the routes.
export const appPaths = [
  '/',
  '/connect',
  '/connections',
  '/inbox',
  '/login',
  '/login/link',
  '/policies',
  '/secrets',
  '/terminal',
  '/workspaces',
] as const;

// Matches one of `paths` as `pathname + search`, with or without a trailing slash.
export function appPathPattern(paths: readonly string[] = appPaths): RegExp {
  const alternatives = paths.map((path) => (path === '/' ? '' : path)).join('|');
  return new RegExp(`^(?:${alternatives})/?(?:\\?.*)?$`);
}
