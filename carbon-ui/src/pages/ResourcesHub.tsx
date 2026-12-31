import React from 'react';
import { Tabs } from '../components/UI';
import { RESOURCE_TABS } from '../app/nav';
import type { PageId } from '../lib/api';

const AppStorePage = React.lazy(() => import('./AppStorePage').then((m) => ({ default: m.AppStorePage })));
const ContainersPage = React.lazy(() => import('./ContainersPage').then((m) => ({ default: m.ContainersPage })));
const DatabasesPage = React.lazy(() => import('./DatabasesPage').then((m) => ({ default: m.DatabasesPage })));
const SitesPage = React.lazy(() => import('./SitesPage').then((m) => ({ default: m.SitesPage })));
const DomainsPage = React.lazy(() => import('./DomainsPage').then((m) => ({ default: m.DomainsPage })));
const BackupsPage = React.lazy(() => import('./BackupsPage').then((m) => ({ default: m.BackupsPage })));
const FilesPage = React.lazy(() => import('./FilesPage').then((m) => ({ default: m.FilesPage })));

export function ResourcesHub({
  activeTab,
  edgeLabel,
  toast,
  onJump,
  onProfileChange,
}: {
  activeTab: PageId;
  edgeLabel: string;
  toast: (m: string, k?: 'ok' | 'err' | 'warn') => void;
  onJump: (p: PageId) => void;
  onProfileChange: () => void;
}) {
  const tabItems = RESOURCE_TABS.map((t) => ({
    id: t.id,
    label: t.id === 'tunnels' ? edgeLabel : t.label,
    icon: t.icon,
  }));

  const currentMeta = RESOURCE_TABS.find((t) => t.id === activeTab) ?? RESOURCE_TABS[0];

  return (
    <div className="space-y-4">
      <div className="-mx-4 border-b border-line bg-canvas/80 px-4 backdrop-blur-sm md:-mx-6 md:px-6">
        <div className="flex flex-wrap items-center justify-between gap-2 pb-2">
          <p className="text-[12px] text-fg-muted">{currentMeta.description}</p>
        </div>
        <Tabs
          items={tabItems}
          active={currentMeta.id}
          onChange={onJump}
          ariaLabel="Infrastructure resources"
          className="border-b-0"
        />
      </div>

      <React.Suspense
        fallback={<div className="py-10 text-center text-[13px] text-fg-muted">Loading {currentMeta.label}…</div>}
      >
        {currentMeta.id === 'containers' && <ContainersPage toast={toast} onJump={onJump} />}
        {currentMeta.id === 'databases' && <DatabasesPage toast={toast} onJump={onJump} />}
        {currentMeta.id === 'sites' && <SitesPage toast={toast} />}
        {currentMeta.id === 'tunnels' && (
          <DomainsPage toast={toast} onJump={onJump} onProfileChange={onProfileChange} />
        )}
        {currentMeta.id === 'backups' && <BackupsPage toast={toast} />}
        {currentMeta.id === 'files' && <FilesPage toast={toast} />}
        {currentMeta.id === 'apps' && <AppStorePage toast={toast} onJump={onJump} />}
      </React.Suspense>
    </div>
  );
}
