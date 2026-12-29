import { useEffect, useState } from 'react';
import { Power } from 'lucide-react';
import { api } from '../lib/api';
import { Button, ConfirmDialog, PageHeader, Panel } from '../components/UI';

export function PackagesPage({ toast }: { toast: (m: string, k?: 'ok' | 'err') => void }) {
  const [updates, setUpdates] = useState<string[]>([]);
  const [pkgs, setPkgs] = useState<any[]>([]);
  const [total, setTotal] = useState(0);
  const [q, setQ] = useState('');
  const [refreshing, setRefreshing] = useState(false);
  const [pkgName, setPkgName] = useState('');
  const [pkgBusy, setPkgBusy] = useState(false);
  const [confirmPkg, setConfirmPkg] = useState<{ title: string; message: string; onConfirm: () => Promise<void> } | null>(null);

  const pkgAction = async (verb: 'install' | 'remove') => {
    const name = pkgName.trim();
    if (!name) return;
    if (verb === 'remove') {
      setConfirmPkg({
        title: 'Remove package',
        message: `Remove package "${name}" from this server?`,
        onConfirm: async () => {
          setPkgBusy(true);
          try {
            await api('/api/packages/remove', { method: 'POST', body: { name } as any });
            toast(`Package removed: ${name}`);
            loadInstalled(); loadUpdates();
          } catch (e: any) { toast(e.message, 'err'); }
          finally { setPkgBusy(false); }
        },
      });
      return;
    }
    setPkgBusy(true);
    try {
      await api('/api/packages/install', { method: 'POST', body: { name } as any });
      toast(`Package installed: ${name}`);
      loadInstalled(); loadUpdates();
    } catch (e: any) { toast(e.message, 'err'); }
    finally { setPkgBusy(false); }
  };

  const loadUpdates = () => api('/api/packages/updates').then((d) => setUpdates(d.updates || [])).catch(() => {});
  const loadInstalled = () => api(`/api/packages/installed?q=${encodeURIComponent(q)}&limit=100`).then((d) => { setPkgs(d.packages || []); setTotal(d.total || 0); }).catch(() => {});

  useEffect(() => { loadUpdates(); }, []);
  useEffect(() => { loadInstalled(); }, [q]);

  const refresh = async () => {
    setRefreshing(true);
    try { await api('/api/packages/refresh', { method: 'POST' }); toast('APT package index refreshed'); loadUpdates(); } catch (e: any) { toast(e.message, 'err'); } finally { setRefreshing(false); }
  };

  const power = (action: 'reboot' | 'poweroff') => {
    const label = action === 'reboot' ? 'REBOOT' : 'POWER OFF';
    setConfirmPkg({
      title: `Confirm ${label}`,
      message: `Are you sure you want to ${label} this server right now?`,
      onConfirm: async () => {
        try { await api('/api/system/power', { method: 'POST', body: { action } as any }); toast(`Server ${action} scheduled`); }
        catch (e: any) { toast(e.message, 'err'); }
      },
    });
  };

  return (
    <div>
      <PageHeader
        title="Packages & Power"
        subtitle="Check Debian APT updates, browse installed packages, and control system power."
        actions={
          <div className="flex items-center gap-2">
            <Button size="sm" onClick={refresh} disabled={refreshing}>{refreshing ? 'Refreshing…' : 'Check Updates'}</Button>
            <Button size="sm" onClick={() => power('reboot')}><Power className="h-3.5 w-3.5" /> Reboot</Button>
            <Button size="sm" variant="danger" onClick={() => power('poweroff')}>Power Off</Button>
          </div>
        }
      />

      <div className="space-y-4">
        <Panel title={`Available Updates (${updates.length})`}>
          {updates.length === 0 ? (
            <div className="text-[13px] text-[#065f46]">System packages are up to date.</div>
          ) : (
            <pre className="max-h-56 overflow-auto rounded-[8px] border border-[#ebebeb] bg-[#fafafa] p-3 font-mono text-[11.5px]">
              {updates.join('\n')}
            </pre>
          )}
        </Panel>

        <Panel title="Install / Remove Package">
          <div className="flex flex-wrap items-center gap-2">
            <input value={pkgName} onChange={(e) => setPkgName(e.target.value)} placeholder="Package name e.g. htop" className="h-8 w-64 rounded-[6px] border border-[#ebebeb] px-2.5 font-mono text-[12.5px]" />
            <Button size="sm" variant="primary" disabled={pkgBusy || !pkgName.trim()} onClick={() => pkgAction('install')}>{pkgBusy ? 'Working…' : 'Install'}</Button>
            <Button size="sm" variant="danger" disabled={pkgBusy || !pkgName.trim()} onClick={() => pkgAction('remove')}>Remove</Button>
            <span className="text-[11.5px] text-[#8f8f8f]">Runs apt-get on this host (panel runs as root via its systemd unit).</span>
          </div>
        </Panel>

        <Panel
          title={`Installed Packages (${total})`}
          actions={<input value={q} onChange={(e) => setQ(e.target.value)} placeholder="Search package…" className="h-7 w-48 rounded-[6px] border border-[#ebebeb] px-2.5 text-[12px]" />}
          bodyClass="p-0"
        >
          <div className="max-h-[420px] overflow-auto">
            <table className="w-full text-left text-[12.5px]">
              <thead className="sticky top-0 border-b border-[#ebebeb] bg-[#fafafa] font-mono text-[10.5px] uppercase text-[#8f8f8f]">
                <tr><th className="px-4 py-2">Package</th><th className="px-4 py-2">Version</th><th className="px-4 py-2">Arch</th></tr>
              </thead>
              <tbody className="divide-y divide-[#ebebeb]">
                {pkgs.map((p) => (
                  <tr key={p.name} className="hover:bg-[#fafafa]">
                    <td className="px-4 py-1.5 font-mono font-medium">{p.name}</td>
                    <td className="px-4 py-1.5 font-mono text-[#666]">{p.version}</td>
                    <td className="px-4 py-1.5 font-mono text-[#8f8f8f]">{p.arch}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </Panel>
      </div>
      <ConfirmDialog
        open={!!confirmPkg}
        title={confirmPkg?.title || ''}
        message={confirmPkg?.message || ''}
        confirmLabel="Confirm"
        onConfirm={async () => { if (confirmPkg) await confirmPkg.onConfirm(); }}
        onClose={() => setConfirmPkg(null)}
      />
    </div>
  );
}
