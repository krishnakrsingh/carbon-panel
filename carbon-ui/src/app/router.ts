import type { PageId } from '../lib/api';

const PAGE_PATHS: Record<PageId, string> = {
  overview: '/',
  sites: '/sites',
  apps: '/apps',
  containers: '/containers',
  databases: '/databases',
  deploys: '/deploys',
  tunnels: '/domains',
  monitors: '/monitors',
  security: '/security',
  processes: '/processes',
  logs: '/logs',
  firewall: '/firewall',
  services: '/services',
  packages: '/packages',
  files: '/files',
  backups: '/backups',
  recovery: '/recovery',
  terminal: '/terminal',
  cron: '/cron',
  hardware: '/hardware',
  activity: '/activity',
  agents: '/agents',
  settings: '/settings',
};

const PATH_TO_PAGE = new Map<string, PageId>(
  (Object.entries(PAGE_PATHS) as [PageId, string][]).map(([id, path]) => [path, id]),
);

export function pageToPath(page: PageId): string {
  return PAGE_PATHS[page] ?? '/';
}

export function pathToPage(pathname: string): PageId {
  const normalized = pathname === '/' ? '/' : pathname.replace(/\/+$/, '') || '/';
  return PATH_TO_PAGE.get(normalized) ?? 'overview';
}

export function readCurrentPage(): PageId {
  if (typeof window === 'undefined') return 'overview';
  return pathToPage(window.location.pathname);
}

export function navigateToPage(page: PageId, replace = false): void {
  if (typeof window === 'undefined') return;
  const target = pageToPath(page);
  if (window.location.pathname === target) return;
  if (replace) {
    window.history.replaceState({ page }, '', target);
  } else {
    window.history.pushState({ page }, '', target);
  }
}
