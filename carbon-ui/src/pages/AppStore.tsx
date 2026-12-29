import React, { useEffect, useMemo, useState } from 'react';
import { Check, ChevronDown, Eye, EyeOff, Plus, RefreshCw, Search, Store, Trash2 } from 'lucide-react';
import {api, type PageId, type StackTemplate, errMsg } from '../lib/api';
import { Badge, Button, ConfirmDialog, Drawer, Modal, PageHeader } from '../components/UI';
import { AppLogo } from '../components/AppLogo';

function generateSecret(len = 24): string {
  const chars = 'ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789';
  const buf = new Uint32Array(len);
  crypto.getRandomValues(buf);
  return Array.from(buf, (n) => chars[n % chars.length]).join('');
}

export function AppStorePage({
  toast,
  onJump,
}: {
  toast: (msg: string, kind?: 'ok' | 'err') => void;
  onJump: (p: PageId) => void;
}) {
  const [apps, setApps] = useState<StackTemplate[]>([]);
  const [runningNames, setRunningNames] = useState<Set<string>>(new Set());
  const [usedPorts, setUsedPorts] = useState<Set<number>>(new Set());
  const [category, setCategory] = useState('All');
  const [query, setQuery] = useState('');
  const [sortBy, setSortBy] = useState<'default' | 'name' | 'port'>('default');
  const [installedOnly, setInstalledOnly] = useState(false);
  const [selected, setSelected] = useState<StackTemplate | null>(null);
  const [deployedSummary, setDeployedSummary] = useState<{
    app: StackTemplate;
    stackName: string;
    port: number;
    secrets: Array<{ key: string; label: string; value: string }>;
  } | null>(null);
  const [stackName, setStackName] = useState('');
  const [desiredPort, setDesiredPort] = useState<number>(0);
  const [envValues, setEnvValues] = useState<Record<string, string>>({});
  const [revealedSecrets, setRevealedSecrets] = useState<Set<string>>(new Set());
  const [showYaml, setShowYaml] = useState(false);
  const [yaml, setYaml] = useState('');
  const [pubCf, setPubCf] = useState(false);
  const [cfSub, setCfSub] = useState('');
  const [cfUrl, setCfUrl] = useState('');
  const [deploying, setDeploying] = useState(false);
  const [importOpen, setImportOpen] = useState(false);
  const [importForm, setImportForm] = useState({ name: '', category: 'Custom', port: '8080', description: '', source_url: '', yaml: '' });
  const [importing, setImporting] = useState(false);
  const [confirmDelete, setConfirmDelete] = useState<StackTemplate | null>(null);

  const load = () => {
    api<StackTemplate[]>('/api/docker/templates').then(setApps).catch((e) => toast(errMsg(e), 'err'));
    api<any[]>('/api/docker/containers')
      .then((list) => {
        const names = new Set<string>();
        const ports = new Set<number>();
        (Array.isArray(list) ? list : []).forEach((c) => {
          const n = ((c.Names || [])[0] || '').replace(/^\//, '').toLowerCase();
          if (n) names.add(n);
          (c.Ports || []).forEach((p: any) => {
            if (typeof p.PublicPort === 'number') ports.add(p.PublicPort);
          });
        });
        setRunningNames(names);
        setUsedPorts((prev) => new Set([...prev, ...ports]));
      })
      .catch(() => {});
    api<Array<{ port: string }>>('/api/network/ports')
      .then((list) => {
        const ports = new Set<number>();
        (Array.isArray(list) ? list : []).forEach((p) => {
          const n = Number(p.port);
          if (Number.isInteger(n) && n > 0) ports.add(n);
        });
        setUsedPorts((prev) => new Set([...prev, ...ports]));
      })
      .catch(() => {});
  };

  useEffect(load, []);

  const nextFreePort = (start: number) => {
    let p = start;
    while (usedPorts.has(p) && p < 65535) p += 1;
    return p;
  };

  const categories = useMemo(() => ['All', ...Array.from(new Set(apps.map((a) => a.category)))], [apps]);
  const filtered = useMemo(() => {
    const q = query.toLowerCase();
    const list = apps.filter((a) => {
      if (category !== 'All' && a.category !== category) return false;
      if (installedOnly && !runningNames.has(a.id)) return false;
      return !q || a.name.toLowerCase().includes(q) || a.description.toLowerCase().includes(q) || a.category.toLowerCase().includes(q);
    });
    if (sortBy === 'name') return [...list].sort((a, b) => a.name.localeCompare(b.name));
    if (sortBy === 'port') return [...list].sort((a, b) => (Number(a.port) || 0) - (Number(b.port) || 0));
    return list;
  }, [apps, category, query, sortBy, installedOnly, runningNames]);

  const openDeploy = (app: StackTemplate) => {
    setSelected(app);
    setDeployedSummary(null);
    setStackName(app.id);
    setDesiredPort(Number(app.port) || 0);
    setYaml(app.yaml);
    setShowYaml(false);
    setRevealedSecrets(new Set());
    const initialEnv: Record<string, string> = {};
    (app.env_schema || []).forEach((f) => {
      initialEnv[f.key] = f.kind === 'secret' && f.required ? generateSecret() : (f.default || '');
    });
    setEnvValues(initialEnv);
    setPubCf(false);
    setCfSub(app.id);
    setCfUrl(`http://127.0.0.1:${app.port}`);
  };

  const applyFreePort = () => {
    if (!selected) return;
    const oldPort = desiredPort || Number(selected.port);
    const free = nextFreePort(oldPort + 1);
    setYaml((prev) => prev.replace(new RegExp(`(?<!\\d)${oldPort}:`), `${free}:`));
    setDesiredPort(free);
    setCfUrl(`http://127.0.0.1:${free}`);
    toast(`Switched host port to ${free}`);
  };

  const toggleReveal = (key: string) => {
    setRevealedSecrets((prev) => {
      const next = new Set(prev);
      if (next.has(key)) next.delete(key);
      else next.add(key);
      return next;
    });
  };

  const deploy = async () => {
    if (!selected) return;
    const name = stackName.trim();
    const schema = selected.env_schema || [];
    const missing = schema.find((f) => f.required && !(envValues[f.key] || '').trim());
    if (missing) {
      toast(`${missing.label} is required`, 'err');
      return;
    }

    setDeploying(true);
    try {
      // Save write-only 0600 .env file first so secrets stay out of YAML & process args.
      const envLines = schema
        .map((f) => [f.key, (envValues[f.key] || '').trim()] as const)
        .filter(([, v]) => v.length > 0)
        .map(([k, v]) => `${k}=${v}`);
      if (envLines.length > 0) {
        await api(`/api/docker/stacks/${encodeURIComponent(name)}/env`, {
          method: 'POST',
          body: { env: envLines.join('\n') } as any,
        });
      }

      await api('/api/docker/compose/deploy', { method: 'POST', body: { name, yaml } as any });
      toast(`Deployed ${selected.name}`);
      if (pubCf && cfSub.trim()) {
        try {
          await api('/api/tunnels/publish', {
            method: 'POST',
            body: { subdomain: cfSub.trim(), service: cfUrl.trim(), protect_access: true } as any,
          });
          toast(`Published ${cfSub.trim()} via Cloudflare Tunnel`);
        } catch (err: unknown) {
          toast(`Deployed, tunnel publish skipped: ${errMsg(err)}`, 'err');
        }
      }
      setDeployedSummary({
        app: selected,
        stackName: name,
        port: desiredPort || Number(selected.port) || 0,
        secrets: schema
          .filter((f) => f.kind === 'secret' && (envValues[f.key] || '').trim())
          .map((f) => ({ key: f.key, label: f.label, value: (envValues[f.key] || '').trim() })),
      });
      load();
    } catch (e: unknown) {
      toast(errMsg(e), 'err');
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
          <div className="flex flex-wrap items-center gap-2">
            <select
              value={sortBy}
              onChange={(e) => setSortBy(e.target.value as 'default' | 'name' | 'port')}
              className="h-8 rounded-[6px] border border-[#ebebeb] bg-white px-2.5 text-[12.5px] text-[#4d4d4d] outline-none focus:border-[#171717]"
            >
              <option value="default">Sort: Featured</option>
              <option value="name">Sort: Name A–Z</option>
              <option value="port">Sort: Port</option>
            </select>
            <button
              type="button"
              onClick={() => setInstalledOnly((v) => !v)}
              className={`h-8 rounded-[6px] border px-2.5 text-[12px] font-medium transition-colors ${
                installedOnly ? 'border-[#171717] bg-[#171717] text-white' : 'border-[#ebebeb] bg-white text-[#4d4d4d] hover:bg-[#fafafa]'
              }`}
            >
              Installed ({runningNames.size})
            </button>
            <Button size="sm" onClick={() => setImportOpen(true)}>
              <Plus className="h-3.5 w-3.5" /> Import Template
            </Button>
            <div className="relative">
              <Search className="pointer-events-none absolute top-2 left-2.5 h-3.5 w-3.5 text-[#a1a1a1]" />
              <input
                value={query}
                onChange={(e) => setQuery(e.target.value)}
                placeholder="Search apps…"
                className="h-8 w-56 rounded-[6px] border border-[#ebebeb] bg-white pl-8 pr-3 text-[13px] outline-none focus:border-[#171717]"
              />
            </div>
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
                    <AppLogo id={app.id} name={app.name} color={app.color} />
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
                {app.custom && (
                  <div className="mt-2.5 flex flex-wrap gap-1.5">
                    <Badge tone="blue">Custom</Badge>
                  </div>
                )}
              </div>
              <div className="mt-4 flex items-center justify-between border-t border-[#f2f2f2] pt-3">
                <span className="font-mono text-[11px] text-[#8f8f8f]">Docker Compose</span>
                <div className="flex items-center gap-1.5">
                  {app.custom && (
                    <Button size="sm" variant="danger" onClick={() => setConfirmDelete(app)}>
                      <Trash2 className="h-3 w-3" />
                    </Button>
                  )}
                  <Button size="sm" variant={installed ? 'secondary' : 'primary'} onClick={() => openDeploy(app)}>
                    {installed ? 'Configure' : 'Install'}
                  </Button>
                </div>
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
        title={deployedSummary ? `${deployedSummary.app.name} Deployed` : selected ? `Deploy ${selected.name}` : ''}
        subtitle={deployedSummary ? `Stack "${deployedSummary.stackName}" is starting` : selected ? `${selected.category} · Default port ${selected.port}` : undefined}
        onClose={() => { setSelected(null); setDeployedSummary(null); }}
      >
        {deployedSummary ? (
          <div className="space-y-4">
            <div className="flex items-center gap-3 rounded-[9px] border border-[#cde5d3] bg-[#f4fbf6] p-3.5">
              <AppLogo id={deployedSummary.app.id} name={deployedSummary.app.name} color={deployedSummary.app.color} />
              <div className="min-w-0">
                <div className="text-[13.5px] font-semibold text-[#171717]">{deployedSummary.app.name} is deployed</div>
                <div className="text-[12px] text-[#4d4d4d]">
                  Port <span className="font-mono">:{deployedSummary.port}</span> · Stack <span className="font-mono">{deployedSummary.stackName}</span>
                </div>
              </div>
            </div>

            {deployedSummary.port > 0 && (
              <div className="flex items-center justify-between gap-3 rounded-[8px] border border-[#ebebeb] bg-white p-3">
                <div className="min-w-0">
                  <div className="text-[11.5px] text-[#8f8f8f]">Direct URL</div>
                  <div className="truncate font-mono text-[12.5px] text-[#171717]">
                    {`http://${location.hostname}:${deployedSummary.port}`}
                  </div>
                </div>
                <a
                  href={`http://${location.hostname}:${deployedSummary.port}`}
                  target="_blank"
                  rel="noreferrer"
                  className="inline-flex h-8 shrink-0 items-center rounded-[6px] border border-[#171717] bg-[#171717] px-3 text-[12px] font-medium text-white hover:opacity-90"
                >
                  Open App
                </a>
              </div>
            )}

            {deployedSummary.secrets.length > 0 && (
              <div className="space-y-2 rounded-[8px] border border-[#ebebeb] bg-white p-3.5">
                <div className="text-[12px] font-semibold text-[#171717]">Generated Credentials (shown once)</div>
                <p className="text-[11.5px] text-[#666]">Saved write-only to the stack&apos;s <code className="font-mono">0600</code> <code className="font-mono">.env</code> file. Copy anything you need now.</p>
                {deployedSummary.secrets.map((s) => (
                  <div key={s.key} className="flex items-center justify-between gap-2 rounded-[6px] border border-[#ebebeb] bg-[#fafafa] px-2.5 py-2">
                    <div className="min-w-0">
                      <div className="text-[11px] text-[#8f8f8f]">{s.label} ({s.key})</div>
                      <div className="truncate font-mono text-[12px] text-[#171717]">{s.value}</div>
                    </div>
                    <Button size="sm" onClick={() => { navigator.clipboard.writeText(s.value); toast(`Copied ${s.key}`); }}>Copy</Button>
                  </div>
                ))}
              </div>
            )}

            <div className="flex justify-end gap-2 border-t border-[#ebebeb] pt-4">
              <Button onClick={() => { setSelected(null); setDeployedSummary(null); }}>Done</Button>
              <Button variant="primary" onClick={() => { setSelected(null); setDeployedSummary(null); onJump('containers'); }}>Go to Containers</Button>
            </div>
          </div>
        ) : selected && (
          <div className="space-y-4">
            <div className="flex items-center gap-3 rounded-[9px] border border-[#ebebeb] bg-[#fafafa] p-3">
              <AppLogo id={selected.id} name={selected.name} color={selected.color} />
              <div className="min-w-0">
                <div className="text-[13.5px] font-semibold text-[#171717]">{selected.name}</div>
                <div className="truncate text-[12px] text-[#666]">{selected.description}</div>
              </div>
            </div>

            {desiredPort > 0 && usedPorts.has(desiredPort) && (
              <div className="flex items-center justify-between gap-3 rounded-[8px] border border-[#f5d08a] bg-[#fffaf0] px-3 py-2.5 text-[12px] text-[#7a4f00]">
                <span>Port <span className="font-mono font-semibold">:{desiredPort}</span> is already in use on this host.</span>
                <Button size="sm" onClick={applyFreePort}>Use :{nextFreePort(desiredPort + 1)}</Button>
              </div>
            )}

            <label className="block">
              <span className="mb-1.5 block text-[12px] font-medium text-[#4d4d4d]">Stack Name</span>
              <input
                value={stackName}
                onChange={(e) => setStackName(e.target.value)}
                className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[13px] outline-none focus:border-[#171717]"
              />
            </label>

            {(selected.env_schema || []).length > 0 && (
              <div className="space-y-3 rounded-[8px] border border-[#ebebeb] bg-white p-3.5">
                <div className="text-[12px] font-semibold text-[#171717]">Configuration</div>
                {(selected.env_schema || []).map((field) => {
                  const isSecret = field.kind === 'secret';
                  const isRevealed = revealedSecrets.has(field.key);
                  return (
                    <div key={field.key}>
                      <span className="mb-1 flex items-center justify-between text-[12px] font-medium text-[#4d4d4d]">
                        <span>
                          {field.label}
                          {field.required && <span className="ml-0.5 text-[#c50000]">*</span>}
                        </span>
                        <span className="font-mono text-[10.5px] text-[#a1a1a1]">{field.key}</span>
                      </span>
                      {field.kind === 'bool' ? (
                        <label className="flex items-center gap-2 text-[12.5px] text-[#4d4d4d]">
                          <input
                            type="checkbox"
                            checked={envValues[field.key] === 'true'}
                            onChange={(e) => setEnvValues((p) => ({ ...p, [field.key]: e.target.checked ? 'true' : 'false' }))}
                            className="h-4 w-4 accent-[#171717]"
                          />
                          <span>{field.help || 'Enable'}</span>
                        </label>
                      ) : (
                        <div className="flex items-center gap-1.5">
                          <div className="relative flex-1">
                            <input
                              type={isSecret && !isRevealed ? 'password' : 'text'}
                              value={envValues[field.key] || ''}
                              onChange={(e) => setEnvValues((p) => ({ ...p, [field.key]: e.target.value }))}
                              placeholder={field.default || (isSecret ? 'Auto-generated secret' : '')}
                              className={`w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12.5px] outline-none focus:border-[#171717] ${isSecret ? 'pr-9' : ''}`}
                            />
                            {isSecret && (
                              <button
                                type="button"
                                onClick={() => toggleReveal(field.key)}
                                className="absolute right-2.5 top-1/2 -translate-y-1/2 text-[#8f8f8f] hover:text-[#171717]"
                                title={isRevealed ? 'Hide' : 'Show'}
                              >
                                {isRevealed ? <EyeOff className="h-3.5 w-3.5" /> : <Eye className="h-3.5 w-3.5" />}
                              </button>
                            )}
                          </div>
                          {isSecret && (
                            <Button
                              size="sm"
                              onClick={() => setEnvValues((p) => ({ ...p, [field.key]: generateSecret() }))}
                              title="Generate new strong secret"
                            >
                              <RefreshCw className="h-3.5 w-3.5" />
                            </Button>
                          )}
                        </div>
                      )}
                      {field.help && field.kind !== 'bool' && (
                        <p className="mt-1 text-[11px] text-[#8f8f8f]">{field.help}</p>
                      )}
                    </div>
                  );
                })}
              </div>
            )}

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

            <div>
              <button
                type="button"
                onClick={() => setShowYaml((v) => !v)}
                className="flex items-center gap-1.5 text-[12px] font-medium text-[#666] transition-colors hover:text-[#171717]"
              >
                <ChevronDown className={`h-3.5 w-3.5 transition-transform ${showYaml ? 'rotate-180' : ''}`} />
                <span>Advanced: Edit Compose YAML</span>
              </button>
              {showYaml && (
                <textarea
                  rows={11}
                  value={yaml}
                  onChange={(e) => setYaml(e.target.value)}
                  className="mt-2 w-full rounded-[6px] border border-[#ebebeb] bg-[#fafafa] p-3 font-mono text-[12px] leading-relaxed outline-none focus:border-[#171717]"
                />
              )}
            </div>

            <div className="flex justify-end gap-2 border-t border-[#ebebeb] pt-4">
              <Button onClick={() => setSelected(null)}>Cancel</Button>
              <Button variant="primary" disabled={deploying} onClick={deploy}>
                {deploying ? 'Deploying…' : 'Deploy Stack'}
              </Button>
            </div>
          </div>
        )}
      </Drawer>

      <Modal
        open={importOpen}
        title="Import Custom App Template"
        onClose={() => setImportOpen(false)}
        footer={
          <>
            <Button onClick={() => setImportOpen(false)}>Cancel</Button>
            <Button
              variant="primary"
              disabled={importing}
              onClick={async () => {
                if (!importForm.name.trim()) {
                  toast('Template name is required', 'err');
                  return;
                }
                if (!importForm.yaml.trim() && !importForm.source_url.trim()) {
                  toast('Paste Compose YAML or a GitHub URL', 'err');
                  return;
                }
                setImporting(true);
                try {
                  await api('/api/docker/templates/custom', { method: 'POST', body: importForm as any });
                  toast(`Imported "${importForm.name.trim()}"`);
                  setImportOpen(false);
                  setImportForm({ name: '', category: 'Custom', port: '8080', description: '', source_url: '', yaml: '' });
                  load();
                } catch (e: unknown) {
                  toast(errMsg(e), 'err');
                } finally {
                  setImporting(false);
                }
              }}
            >
              {importing ? 'Importing…' : 'Save Template'}
            </Button>
          </>
        }
      >
        <div className="space-y-3">
          <div className="grid grid-cols-1 gap-3 sm:grid-cols-3">
            <label className="block sm:col-span-2">
              <span className="mb-1 block text-[12px] font-medium text-[#4d4d4d]">Template name</span>
              <input value={importForm.name} onChange={(e) => setImportForm({ ...importForm, name: e.target.value })} placeholder="My App" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-1.5 text-[13px]" />
            </label>
            <label className="block">
              <span className="mb-1 block text-[12px] font-medium text-[#4d4d4d]">Default port</span>
              <input value={importForm.port} onChange={(e) => setImportForm({ ...importForm, port: e.target.value })} placeholder="8080" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-1.5 font-mono text-[13px]" />
            </label>
          </div>
          <label className="block">
            <span className="mb-1 block text-[12px] font-medium text-[#4d4d4d]">Description</span>
            <input value={importForm.description} onChange={(e) => setImportForm({ ...importForm, description: e.target.value })} placeholder="Short description of this stack" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-1.5 text-[13px]" />
          </label>
          <label className="block">
            <span className="mb-1 block text-[12px] font-medium text-[#4d4d4d]">GitHub / Raw Compose URL (optional)</span>
            <input value={importForm.source_url} onChange={(e) => setImportForm({ ...importForm, source_url: e.target.value })} placeholder="https://github.com/org/repo/blob/main/docker-compose.yml" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-1.5 font-mono text-[12px]" />
          </label>
          <label className="block">
            <span className="mb-1 block text-[12px] font-medium text-[#4d4d4d]">Or paste docker-compose.yml</span>
            <textarea rows={7} value={importForm.yaml} onChange={(e) => setImportForm({ ...importForm, yaml: e.target.value })} placeholder={"services:\n  app:\n    image: nginx:alpine\n    ports:\n      - \"8080:80\""} className="w-full rounded-[6px] border border-[#ebebeb] bg-[#fafafa] p-2.5 font-mono text-[12px]" />
          </label>
        </div>
      </Modal>

      <ConfirmDialog
        open={!!confirmDelete}
        title="Delete custom template"
        message={`Remove "${confirmDelete?.name || ''}" from your App Store?`}
        confirmLabel="Delete"
        onConfirm={async () => {
          if (!confirmDelete) return;
          try {
            await api(`/api/docker/templates/custom/${encodeURIComponent(confirmDelete.id)}`, { method: 'DELETE' });
            toast('Custom template removed');
            load();
          } catch (e: unknown) {
            toast(errMsg(e), 'err');
          }
        }}
        onClose={() => setConfirmDelete(null)}
      />
    </div>
  );
}
