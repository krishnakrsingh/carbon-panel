import React from 'react';
import { errMsg, fmtBytes } from '../../lib/api';
import { Button, Drawer, Modal } from '../../components/UI';
import { containersApi, type ContainerInspect, type ContainerStats } from './api';

export interface LimitTarget {
  id: string;
  name: string;
  cpus: string;
  memory_mb: string;
  restart: string;
}

export interface NewContainerForm {
  name: string;
  image: string;
  ports: string;
  env: string;
  volumes: string;
  restart: string;
}

export function ContainerInspectorDrawer({
  insp,
  inspTab,
  setInspTab,
  inspInfo,
  inspStats,
  logLines,
  logFilter,
  setLogFilter,
  logsPaused,
  setLogsPaused,
  onClearLogs,
  onClose,
  toast,
}: {
  insp: { id: string; name: string } | null;
  inspTab: 'logs' | 'stats' | 'info';
  setInspTab: (t: 'logs' | 'stats' | 'info') => void;
  inspInfo: ContainerInspect | null;
  inspStats: ContainerStats | null;
  logLines: string[];
  logFilter: string;
  setLogFilter: (v: string) => void;
  logsPaused: boolean;
  setLogsPaused: React.Dispatch<React.SetStateAction<boolean>>;
  onClearLogs: () => void;
  onClose: () => void;
  toast: (m: string, k?: 'ok' | 'err') => void;
}) {
  const filteredLogs = logFilter
    ? logLines.filter((l) => l.toLowerCase().includes(logFilter.toLowerCase()))
    : logLines;

  return (
    <Drawer open={!!insp} title={insp?.name || ''} subtitle={insp?.id} onClose={onClose}>
      <div className="mb-4 flex gap-1 border-b border-[#ebebeb]">
        {(['logs', 'stats', 'info'] as const).map((t) => (
          <button
            key={t}
            onClick={() => setInspTab(t)}
            className={`-mb-px border-b-2 px-3 py-1.5 text-[13px] font-medium capitalize ${
              inspTab === t ? 'border-[#171717] text-[#171717]' : 'border-transparent text-[#8f8f8f]'
            }`}
          >
            {t}
          </button>
        ))}
      </div>
      {inspTab === 'logs' && (
        <div>
          <div className="mb-2 flex flex-wrap gap-2">
            <input
              value={logFilter}
              onChange={(e) => setLogFilter(e.target.value)}
              placeholder="Filter logs (e.g. error, warn)…"
              className="flex-1 rounded-[6px] border border-[#ebebeb] px-3 py-1.5 text-[12.5px]"
            />
            <Button size="sm" onClick={() => setLogsPaused((v) => !v)}>
              {logsPaused ? 'Resume' : 'Pause'}
            </Button>
            <Button size="sm" onClick={onClearLogs}>Clear</Button>
            <Button
              size="sm"
              onClick={() => {
                navigator.clipboard.writeText(filteredLogs.join('\n'));
                toast('Copied');
              }}
            >
              Copy
            </Button>
            <Button
              size="sm"
              onClick={() => {
                const blob = new Blob([filteredLogs.join('\n')], { type: 'text/plain' });
                const a = document.createElement('a');
                a.href = URL.createObjectURL(blob);
                a.download = `${insp?.name || 'container'}-logs.txt`;
                a.click();
                URL.revokeObjectURL(a.href);
              }}
            >
              Download
            </Button>
          </div>
          <pre className="h-[460px] overflow-auto whitespace-pre-wrap rounded-[8px] bg-[#171717] p-3.5 font-mono text-[11.5px] leading-relaxed text-[#ededed]">
            {filteredLogs.join('\n') || 'Waiting for log output…'}
          </pre>
        </div>
      )}
      {inspTab === 'stats' && (
        <div className="grid grid-cols-2 gap-3">
          <div className="rounded-[8px] border border-[#ebebeb] p-4">
            <div className="text-[11px] uppercase text-[#8f8f8f]">CPU</div>
            <div className="mt-1 text-[24px] font-semibold">{inspStats ? `${inspStats.cpu_percent}%` : '—'}</div>
          </div>
          <div className="rounded-[8px] border border-[#ebebeb] p-4">
            <div className="text-[11px] uppercase text-[#8f8f8f]">Memory</div>
            <div className="mt-1 text-[24px] font-semibold">{inspStats ? fmtBytes(inspStats.mem_usage_bytes) : '—'}</div>
          </div>
          <div className="rounded-[8px] border border-[#ebebeb] p-4">
            <div className="text-[11px] uppercase text-[#8f8f8f]">PIDs</div>
            <div className="mt-1 text-[24px] font-semibold">{inspStats?.pids ?? '—'}</div>
          </div>
          <div className="rounded-[8px] border border-[#ebebeb] p-4">
            <div className="text-[11px] uppercase text-[#8f8f8f]">Limit</div>
            <div className="mt-1 text-[24px] font-semibold">{inspStats ? fmtBytes(inspStats.mem_limit_bytes) : '—'}</div>
          </div>
        </div>
      )}
      {inspTab === 'info' && inspInfo && (
        <div className="space-y-4 text-[12.5px]">
          <div className="divide-y divide-[#ebebeb] rounded-[8px] border border-[#ebebeb] px-3.5">
            <div className="flex justify-between py-2"><span className="text-[#8f8f8f]">Image</span><span className="font-mono">{inspInfo.image}</span></div>
            <div className="flex justify-between py-2"><span className="text-[#8f8f8f]">State</span><span className="font-mono">{inspInfo.state}</span></div>
            <div className="flex justify-between py-2"><span className="text-[#8f8f8f]">Restart Policy</span><span className="font-mono">{inspInfo.restart_policy}</span></div>
          </div>
          <div>
            <div className="mb-1.5 text-[12px] font-semibold text-[#4d4d4d]">Environment Variables</div>
            <pre className="max-h-56 overflow-auto rounded-[8px] border border-[#ebebeb] bg-[#fafafa] p-3 font-mono text-[11.5px]">
              {(inspInfo.env || []).join('\n') || 'None'}
            </pre>
          </div>
        </div>
      )}
    </Drawer>
  );
}

export function CreateContainerModal({
  open,
  newCt,
  setNewCt,
  onCreate,
  onClose,
}: {
  open: boolean;
  newCt: NewContainerForm;
  setNewCt: React.Dispatch<React.SetStateAction<NewContainerForm>>;
  onCreate: () => void;
  onClose: () => void;
}) {
  return (
    <Modal
      open={open}
      title="Create Container"
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" onClick={onCreate}>Create &amp; Start</Button>
        </>
      }
    >
      <div className="space-y-3">
        <div className="grid grid-cols-2 gap-3">
          <label className="block"><span className="mb-1 block text-[12px] text-[#4d4d4d]">Name</span><input value={newCt.name} onChange={(e) => setNewCt({ ...newCt, name: e.target.value })} placeholder="my-app" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-1.5 font-mono text-[13px]" /></label>
          <label className="block"><span className="mb-1 block text-[12px] text-[#4d4d4d]">Image</span><input value={newCt.image} onChange={(e) => setNewCt({ ...newCt, image: e.target.value })} placeholder="nginx:alpine" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-1.5 font-mono text-[13px]" /></label>
        </div>
        <label className="block"><span className="mb-1 block text-[12px] text-[#4d4d4d]">Ports (one per line, e.g. 8080:80)</span><textarea rows={2} value={newCt.ports} onChange={(e) => setNewCt({ ...newCt, ports: e.target.value })} className="w-full rounded-[6px] border border-[#ebebeb] p-2 font-mono text-[12px]" /></label>
        <label className="block"><span className="mb-1 block text-[12px] text-[#4d4d4d]">Environment (KEY=VAL per line)</span><textarea rows={2} value={newCt.env} onChange={(e) => setNewCt({ ...newCt, env: e.target.value })} className="w-full rounded-[6px] border border-[#ebebeb] p-2 font-mono text-[12px]" /></label>
        <label className="block"><span className="mb-1 block text-[12px] text-[#4d4d4d]">Volumes (host:container per line)</span><textarea rows={2} value={newCt.volumes} onChange={(e) => setNewCt({ ...newCt, volumes: e.target.value })} className="w-full rounded-[6px] border border-[#ebebeb] p-2 font-mono text-[12px]" /></label>
      </div>
    </Modal>
  );
}

export function ContainerLimitsModal({
  limitCt,
  setLimitCt,
  onSaved,
  toast,
}: {
  limitCt: LimitTarget | null;
  setLimitCt: React.Dispatch<React.SetStateAction<LimitTarget | null>>;
  onSaved: () => void;
  toast: (m: string, k?: 'ok' | 'err') => void;
}) {
  return (
    <Modal
      open={!!limitCt}
      title={limitCt ? `Resource Limits · ${limitCt.name}` : 'Resource Limits'}
      onClose={() => setLimitCt(null)}
      footer={
        <>
          <Button onClick={() => setLimitCt(null)}>Cancel</Button>
          <Button
            variant="primary"
            onClick={async () => {
              if (!limitCt) return;
              const body: Record<string, unknown> = {};
              if (limitCt.cpus.trim()) body.cpus = Number(limitCt.cpus);
              if (limitCt.memory_mb.trim()) body.memory_mb = Number(limitCt.memory_mb);
              if (limitCt.restart) body.restart = limitCt.restart;
              try {
                await containersApi.updateLimits(limitCt.id, body);
                toast(`Updated limits on ${limitCt.name}`);
                setLimitCt(null);
                onSaved();
              } catch (e: unknown) {
                toast(errMsg(e), 'err');
              }
            }}
          >
            Apply Live
          </Button>
        </>
      }
    >
      {limitCt && (
        <div className="space-y-3">
          <p className="text-[12px] text-[#666]">
            Updates take effect immediately via <span className="font-mono">docker update</span> without recreating the container.
          </p>
          <div className="grid grid-cols-2 gap-3">
            <label className="block">
              <span className="mb-1 block text-[12px] text-[#4d4d4d]">CPU Limit (cores, optional)</span>
              <input value={limitCt.cpus} onChange={(e) => setLimitCt({ ...limitCt, cpus: e.target.value })} placeholder="e.g. 1.5" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-1.5 font-mono text-[13px]" />
            </label>
            <label className="block">
              <span className="mb-1 block text-[12px] text-[#4d4d4d]">Memory Limit (MB, optional)</span>
              <input value={limitCt.memory_mb} onChange={(e) => setLimitCt({ ...limitCt, memory_mb: e.target.value })} placeholder="e.g. 512" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-1.5 font-mono text-[13px]" />
            </label>
          </div>
          <label className="block">
            <span className="mb-1 block text-[12px] text-[#4d4d4d]">Restart Policy</span>
            <select value={limitCt.restart} onChange={(e) => setLimitCt({ ...limitCt, restart: e.target.value })} className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-1.5 text-[13px]">
              <option value="unless-stopped">unless-stopped</option>
              <option value="always">always</option>
              <option value="on-failure">on-failure</option>
              <option value="no">no</option>
            </select>
          </label>
        </div>
      )}
    </Modal>
  );
}
