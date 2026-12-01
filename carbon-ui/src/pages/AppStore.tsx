import React, { useEffect, useMemo, useState } from 'react';
import { Check, Search, Store } from 'lucide-react';
import { api, type PageId, type StackTemplate } from '../lib/api';
import { Badge, Button, Drawer, PageHeader } from '../components/UI';

export function AppStorePage({
  toast,
  onJump,
}: {
  toast: (msg: string, kind?: 'ok' | 'err') => void;
  onJump: (p: PageId) => void;
}) {
  const [apps, setApps] = useState<StackTemplate[]>([]);
  const [runningNames, setRunningNames] = useState<Set<string>>(new Set());
  const [category, setCategory] = useState('All');
  const [query, setQuery] = useState('');
  const [selected, setSelected] = useState<StackTemplate | null>(null);
  const [stackName, setStackName] = useState('');
  const [yaml, setYaml] = useState('');
  const [pubCf, setPubCf] = useState(false);
  const [cfSub, setCfSub] = useState('');
  const [cfUrl, setCfUrl] = useState('');
  const [deploying, setDeploying] = useState(false);

  const load = () => {
    api<StackTemplate[]>('/api/docker/templates').then(setApps).catch((e) => toast(e.message, 'err'));
    api<any[]>('/api/docker/containers')
      .then((list) => {
        const names = new Set<string>();
        (Array.isArray(list) ? list : []).forEach((c) => {
          const n = ((c.Names || [])[0] || '').replace(/^\//, '').toLowerCase();
          if (n) names.add(n);
        });
        setRunningNames(names);
      })
      .catch(() => {});
  };

  useEffect(load, []);

  const categories = useMemo(() => ['All', ...Array.from(new Set(apps.map((a) => a.category)))], [apps]);
  const filtered = useMemo(() => {
    const q = query.toLowerCase();
    return apps.filter((a) => {
      if (category !== 'All' && a.category !== category) return false;
      return !q || a.name.toLowerCase().includes(q) || a.description.toLowerCase().includes(q) || a.category.toLowerCase().includes(q);
    });
  }, [apps, category, query]);

  const openDeploy = (app: StackTemplate) => {
    setSelected(app);
    setStackName(app.id);
    setYaml(app.yaml);
    setPubCf(false);
    setCfSub(app.id);
    setCfUrl(`http://127.0.0.1:${app.port}`);
  };

  const deploy = async () => {
    if (!selected) return;
    setDeploying(true);
    try {
      await api('/api/docker/compose/deploy', { method: 'POST', body: { name: stackName.trim(), yaml } as any });
      toast(`Deployed ${selected.name}`);
      if (pubCf && cfSub.trim()) {
        try {
          await api('/api/tunnels/publish', {
            method: 'POST',
            body: { subdomain: cfSub.trim(), service: cfUrl.trim(), protect_access: true } as any,
          });
          toast(`Published ${cfSub.trim()} via Cloudflare Tunnel`);
        } catch (err: any) {
          toast(`Deployed, tunnel publish skipped: ${err.message}`, 'err');
        }
      }
      setSelected(null);
      load();
      onJump('containers');
    } catch (e: any) {
      toast(e.message, 'err');
    } finally {
      setDeploying(false);
    }
  };

  return (
    <div>
      <PageHeader
        title="App Store"
        subtitle={`${apps.length} curated self-hosted apps ready for one-click Docker Compose deployment.`}
        actions={
          <div className="relative">
            <Search className="pointer-events-none absolute top-2 left-2.5 h-3.5 w-3.5 text-[#a1a1a1]" />
            <input
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              placeholder="Search apps…"
              className="h-8 w-56 rounded-[6px] border border-[#ebebeb] bg-white pl-8 pr-3 text-[13px] outline-none focus:border-[#171717]"
            />
          </div>
        }
      />

      <div className="mb-4 flex flex-wrap gap-1.5">
        {categories.map((cat) => (
          <button
            key={cat}
            onClick={() => setCategory(cat)}
            className={`rounded-full border px-3 py-1 text-[12px] font-medium transition-colors ${
              category === cat
                ? 'border-[#171717] bg-[#171717] text-white'
                : 'border-[#ebebeb] bg-white text-[#4d4d4d] hover:border-[#d4d4d4] hover:text-[#171717]'
            }`}
          >
            {cat}
          </button>
        ))}
      </div>

      <div className="grid grid-cols-1 gap-3.5 md:grid-cols-2 xl:grid-cols-3">
        {filtered.map((app) => {
          const installed = runningNames.has(app.id);
          return (
            <div
              key={app.id}
              className="flex flex-col justify-between rounded-[10px] border border-[#ebebeb] bg-white p-4 shadow-[0_1px_1px_rgba(0,0,0,0.03)] transition-colors hover:border-[#c8c8c8]"
            >
              <div>
                <div className="mb-3 flex items-start justify-between gap-3">
                  <div className="flex items-center gap-3">
                    <div
                      className="flex h-10 w-10 shrink-0 items-center justify-center rounded-[9px] text-[14px] font-bold text-white"
                      style={{ backgroundColor: app.color }}
                    >
                      {app.name.slice(0, 2).toUpperCase()}
                    </div>
                    <div>
                      <div className="text-[14px] font-semibold tracking-[-0.02em] text-[#171717]">{app.name}</div>
                      <div className="font-mono text-[11px] text-[#8f8f8f]">{app.category} &middot; :{app.port}</div>
                    </div>
                  </div>
                  {installed && (
                    <Badge tone="ok">
                      <Check className="h-3 w-3" /> Installed
                    </Badge>
                  )}
                </div>
                <p className="text-[12.5px] leading-relaxed text-[#555]">{app.description}</p>
              </div>
              <div className="mt-4 flex items-center justify-between border-t border-[#f2f2f2] pt-3">
                <span className="font-mono text-[11px] text-[#8f8f8f]">Docker Compose</span>
                <Button size="sm" variant={installed ? 'secondary' : 'primary'} onClick={() => openDeploy(app)}>
                  {installed ? 'Configure' : 'Install'}
                </Button>
              </div>
            </div>
          );
        })}
      </div>

      {filtered.length === 0 && (
        <div className="mt-8 flex flex-col items-center py-12 text-center text-[#8f8f8f]">
          <Store className="mb-2 h-8 w-8 opacity-40" />
          <div className="text-[13px]">No matching apps found.</div>
        </div>
      )}

      <Drawer
        open={!!selected}
        title={selected ? `Deploy ${selected.name}` : ''}
        subtitle={selected ? `${selected.category} · Default port ${selected.port}` : undefined}
        onClose={() => setSelected(null)}
      >
        <div className="space-y-4">
          <label className="block">
            <span className="mb-1.5 block text-[12px] font-medium text-[#4d4d4d]">Stack Name</span>
            <input
              value={stackName}
              onChange={(e) => setStackName(e.target.value)}
              className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[13px] outline-none focus:border-[#171717]"
            />
          </label>
          <label className="block">
            <span className="mb-1.5 block text-[12px] font-medium text-[#4d4d4d]">Compose YAML (editable)</span>
            <textarea
              rows={12}
              value={yaml}
              onChange={(e) => setYaml(e.target.value)}
              className="w-full rounded-[6px] border border-[#ebebeb] bg-[#fafafa] p-3 font-mono text-[12px] leading-relaxed outline-none focus:border-[#171717]"
            />
          </label>
          <div className="rounded-[8px] border border-[#ebebeb] bg-[#fafafa] p-3.5">
            <label className="flex items-center gap-2 text-[13px] font-medium text-[#171717]">
              <input type="checkbox" checked={pubCf} onChange={(e) => setPubCf(e.target.checked)} className="h-4 w-4 accent-[#171717]" />
              Publish on Cloudflare Tunnel after deploy
            </label>
            {pubCf && (
              <div className="mt-3 grid grid-cols-1 gap-3 sm:grid-cols-2">
                <input
                  value={cfSub}
                  onChange={(e) => setCfSub(e.target.value)}
                  placeholder="subdomain"
                  className="rounded-[6px] border border-[#ebebeb] bg-white px-3 py-1.5 font-mono text-[12.5px]"
                />
                <input
                  value={cfUrl}
                  onChange={(e) => setCfUrl(e.target.value)}
                  placeholder="http://127.0.0.1:8080"
                  className="rounded-[6px] border border-[#ebebeb] bg-white px-3 py-1.5 font-mono text-[12.5px]"
                />
              </div>
            )}
          </div>
          <div className="flex justify-end gap-2 border-t border-[#ebebeb] pt-4">
            <Button onClick={() => setSelected(null)}>Cancel</Button>
            <Button variant="primary" disabled={deploying} onClick={deploy}>
              {deploying ? 'Deploying…' : 'Deploy Stack'}
            </Button>
          </div>
        </div>
      </Drawer>
    </div>
  );
}
