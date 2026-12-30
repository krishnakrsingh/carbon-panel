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
}

export interface NavGroup {
  label: string;
  items: NavItem[];
}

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
    label: 'Edge & monitoring',
    items: [
      { id: 'tunnels', label: 'Domains & Tunnels', icon: Globe },
      { id: 'monitors', label: 'Uptime Monitors', icon: Activity },
      { id: 'logs', label: 'System Logs', icon: ScrollText },
    ],
  },
  {
    label: 'Tools & data',
    items: [
      { id: 'files', label: 'Files', icon: FolderOpen },
      { id: 'backups', label: 'Backups', icon: Archive },
      { id: 'terminal', label: 'Terminal', icon: TerminalSquare },
      { id: 'cron', label: 'Cron Jobs', icon: Clock },
    ],
  },
  {
    label: 'System',
    items: [
      { id: 'security', label: 'Security Center', icon: ShieldCheck },
      { id: 'processes', label: 'Processes', icon: Cpu },
      { id: 'firewall', label: 'Firewall & Ports', icon: ShieldCheck },
      { id: 'services', label: 'Services', icon: Server },
      { id: 'packages', label: 'Packages & Power', icon: Package },
      { id: 'hardware', label: 'Hardware & Wi-Fi', icon: Wifi },
      { id: 'settings', label: 'Settings', icon: Settings },
    ],
  },
];
