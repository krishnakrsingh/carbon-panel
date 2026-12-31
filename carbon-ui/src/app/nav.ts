import type React from 'react';
import {
  Activity,
  Archive,
  Bot,
  Box,
  Clock,
  Cpu,
  Database,
  FolderOpen,
  GitBranch,
  Globe,
  History,
  Layers,
  LayoutDashboard,
  LayoutTemplate,
  Package,
  ScrollText,
  Server,
  Settings,
  ShieldCheck,
  Store,
  TerminalSquare,
  Wifi,
} from 'lucide-react';
import type { PageId } from '../lib/api';

export interface NavItem {
  id: PageId;
  label: string;
  icon: React.ComponentType<{ className?: string }>;
  /** Demoted out of primary sidebar into the collapsed "Advanced & frozen" drawer. */
  advanced?: boolean;
  /** Explicitly frozen by docs/PRODUCT.md non-goals. Always also `advanced`. */
  frozen?: boolean;
  /** Short, doc-backed reason shown as a tooltip / advanced footnote. */
  reason?: string;
}

export interface NavGroup {
  label: string;
  items: NavItem[];
  advanced?: boolean;
}

export interface ResourceTabItem {
  id: PageId;
  label: string;
  icon: React.ComponentType<{ className?: string }>;
  description: string;
}

/**
 * Infrastructure resources consolidated under the single `Resources` hub.
 * Every route remains directly addressable via `router.ts` and `⌘K`.
 */
export const RESOURCE_TABS: ResourceTabItem[] = [
  { id: 'containers', label: 'Containers', icon: Box, description: 'Docker containers, compose stacks, logs, and exec.' },
  { id: 'databases', label: 'Databases', icon: Database, description: 'Loopback-bound database instances, users, and dumps.' },
  { id: 'sites', label: 'Sites', icon: LayoutTemplate, description: 'Nginx/Caddy virtual hosts and TLS certificates.' },
  { id: 'tunnels', label: 'Domains & Tunnels', icon: Globe, description: 'Custom domains, HTTPS, DNS, and Cloudflare Tunnels.' },
  { id: 'backups', label: 'Backups', icon: Archive, description: 'Scheduled and on-demand database and file snapshots.' },
  { id: 'files', label: 'Files', icon: FolderOpen, description: 'Server filesystem browser with protected-path guards.' },
  { id: 'apps', label: 'Templates', icon: Store, description: 'Golden-path stack templates and one-click deploys.' },
];

export const RESOURCE_TAB_IDS: ReadonlySet<PageId> = new Set(RESOURCE_TABS.map((t) => t.id));

/**
 * Secondary system utilities kept directly reachable via top bar, Settings,
 * and `⌘K` without crowding the primary sidebar.
 */
export const SYSTEM_UTILITIES: NavItem[] = [
  { id: 'security', label: 'Security Center', icon: ShieldCheck },
  { id: 'terminal', label: 'Terminal', icon: TerminalSquare },
];

/**
 * Slim 7-item primary sidebar focused on Carbon's two halves:
 * - Control (Observe · Govern · Recover)
 * - Infrastructure (Dokploy-style Projects + tabbed Resources hub)
 * - System (Settings)
 */
export const NAV_GROUPS: NavGroup[] = [
  {
    label: 'Control',
    items: [
      { id: 'overview', label: 'Home', icon: LayoutDashboard },
      { id: 'agents', label: 'Agents', icon: Bot },
      { id: 'activity', label: 'Activity', icon: Activity },
      { id: 'recovery', label: 'Recovery', icon: History },
    ],
  },
  {
    label: 'Infrastructure',
    items: [
      { id: 'deploys', label: 'Projects', icon: GitBranch },
      { id: 'containers', label: 'Resources', icon: Layers },
    ],
  },
  {
    label: 'System',
    items: [
      { id: 'settings', label: 'Settings', icon: Settings },
    ],
  },
  {
    label: 'Advanced & frozen',
    advanced: true,
    items: [
      {
        id: 'monitors',
        label: 'Uptime Monitors',
        icon: Activity,
        advanced: true,
        reason: 'Breadth feature outside the agent golden path (PRODUCT.md non-goal: competing on panel breadth).',
      },
      {
        id: 'logs',
        label: 'System Logs',
        icon: ScrollText,
        advanced: true,
        reason: 'Host syslog diagnostics. The agent audit trail is Activity (kept in primary nav).',
      },
      {
        id: 'cron',
        label: 'Cron Jobs',
        icon: Clock,
        advanced: true,
        reason: 'Power-user scheduler for arbitrary host jobs. Backup schedules live in Backups.',
      },
      {
        id: 'processes',
        label: 'Processes',
        icon: Cpu,
        advanced: true,
        reason: 'Power-user process manager; app workloads run under Containers / Compose.',
      },
      {
        id: 'services',
        label: 'Services',
        icon: Server,
        advanced: true,
        reason: 'Power-user systemd service manager; app workloads run under Containers / Compose.',
      },
      {
        id: 'firewall',
        label: 'Firewall & Ports',
        icon: ShieldCheck,
        advanced: true,
        frozen: true,
        reason: 'Frozen: PRODUCT.md non-goal — firewall/WAF/Fail2ban GUIs are not a selling point. Route kept reachable.',
      },
      {
        id: 'packages',
        label: 'Packages & Power',
        icon: Package,
        advanced: true,
        frozen: true,
        reason: 'Frozen: PRODUCT.md non-goal — package-manager GUIs are not a selling point. Updates, reboot and power remain reachable here.',
      },
      {
        id: 'hardware',
        label: 'Hardware & Wi-Fi',
        icon: Wifi,
        advanced: true,
        reason: 'Niche bare-metal / Wi-Fi tooling (hidden automatically unless a wireless interface exists).',
      },
    ],
  },
];

/** Sidebar primary entries (7 core items). */
export const PRIMARY_NAV_ITEMS: NavItem[] = NAV_GROUPS.filter((g) => !g.advanced).flatMap((g) => g.items);

/** Entries shown only inside the collapsible Advanced section. */
export const ADVANCED_NAV_ITEMS: NavItem[] = NAV_GROUPS.filter((g) => g.advanced).flatMap((g) => g.items);

/** All sidebar entries (no duplicates). */
export const ALL_NAV_ITEMS: NavItem[] = [...PRIMARY_NAV_ITEMS, ...ADVANCED_NAV_ITEMS];

/** Every searchable route for the command palette (`⌘K`). */
export const SEARCHABLE_ROUTES: Array<NavItem & { group: string }> = [
  ...NAV_GROUPS.filter((g) => !g.advanced).flatMap((g) =>
    g.items.map((i) => ({ ...i, group: g.label })),
  ),
  ...RESOURCE_TABS.filter((t) => t.id !== 'containers').map((t) => ({
    id: t.id,
    label: t.label,
    icon: t.icon,
    group: 'Resources',
  })),
  ...SYSTEM_UTILITIES.map((u) => ({ ...u, group: 'System' })),
  ...ADVANCED_NAV_ITEMS.map((i) => ({ ...i, group: 'Advanced' })),
];

/** Resolves the sidebar item id that should appear active for any given route. */
export function activeSidebarId(page: PageId): PageId {
  if (RESOURCE_TAB_IDS.has(page)) return 'containers';
  if (page === 'security' || page === 'terminal') return 'settings';
  return page;
}
