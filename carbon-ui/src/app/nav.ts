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
  /**
   * Demoted out of the primary nav into the bottom "Advanced" section.
   * Used for power-user / breadth / niche panels that are not part of the
   * agent golden path. Routes are never removed.
   */
  advanced?: boolean;
  /**
   * Explicitly frozen by docs/PRODUCT.md "Non-goals (frozen; do not add
   * features here)". Frozen entries are always also `advanced`.
   */
  frozen?: boolean;
  /** Short, doc-backed reason shown as a tooltip / advanced footnote. */
  reason?: string;
}

export interface NavGroup {
  label: string;
  items: NavItem[];
  /** The bottom collapsible "Advanced & frozen" group. */
  advanced?: boolean;
}

/**
 * Primary navigation is curated around the agent golden path
 * (see docs/PRODUCT.md "What we keep" and docs/STATUS.md Phase 3:
 * "Hide/remove frozen features from navigation").
 *
 * Frozen / power-user / breadth panels live in the final `advanced` group so
 * every route stays reachable — nothing is deleted.
 */
export const NAV_GROUPS: NavGroup[] = [
  {
    label: 'Agent control',
    items: [
      { id: 'agents', label: 'Agents & MCP', icon: Bot },
      { id: 'overview', label: 'Overview', icon: LayoutDashboard },
      { id: 'activity', label: 'Activity', icon: Activity },
    ],
  },
  {
    label: 'Deploy & runtime',
    items: [
      { id: 'deploys', label: 'Deployments', icon: GitBranch },
      { id: 'sites', label: 'Websites', icon: LayoutTemplate },
      { id: 'containers', label: 'Containers', icon: Box },
      { id: 'databases', label: 'Databases', icon: Database },
      { id: 'apps', label: 'App Store', icon: Store },
    ],
  },
  {
    label: 'Domains & Edge',
    items: [
      { id: 'tunnels', label: 'Domains & Tunnels', icon: Globe },
    ],
  },
  {
    label: 'Tools & data',
    items: [
      { id: 'files', label: 'Files', icon: FolderOpen },
      { id: 'backups', label: 'Backups', icon: Archive },
      { id: 'terminal', label: 'Terminal', icon: TerminalSquare },
    ],
  },
  {
    label: 'System',
    items: [
      { id: 'security', label: 'Security Center', icon: ShieldCheck },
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

/** All entries in display order (primary first, then advanced). */
export const ALL_NAV_ITEMS: NavItem[] = NAV_GROUPS.flatMap((g) => g.items);

/** Entries shown in the primary sidebar (excludes the advanced group). */
export const PRIMARY_NAV_ITEMS: NavItem[] = NAV_GROUPS.filter((g) => !g.advanced).flatMap((g) => g.items);

/** Entries shown only inside the collapsible Advanced section. */
export const ADVANCED_NAV_ITEMS: NavItem[] = NAV_GROUPS.filter((g) => g.advanced).flatMap((g) => g.items);
