import React, { useEffect, useState } from 'react';
import { GitBranch, History, Play, Plus, RefreshCw, RotateCcw, Sparkles, Trash2 } from 'lucide-react';
import { api, fmtTime } from '../lib/api';
import { Badge, Button, EmptyState, Modal, PageHeader, Panel } from '../components/UI';

export function ProjectsPage({ toast }: { toast: (m: string, k?: 'ok' | 'err') => void }) {
  const [list, setList] = useState<any[]>([]);
  const [open, setOpen] = useState(false);
  const [step, setStep] = useState(1);
  const [name, setName] = useState('');
  const [repoUrl, setRepoUrl] = useState('');
  const [branch, setBranch] = useState('main');
  const [branches, setBranches] = useState<string[]>([]);
  const [detected, setDetected] = useState<any>(null);
  const [targetType, setTargetType] = useState('dockerfile');
  const [appPort, setAppPort] = useState('3000');
  const [domain, setDomain] = useState('');
  const [composeFile, setComposeFile] = useState('compose.yml');
  const [healthPath, setHealthPath] = useState('/');
  const [envVars, setEnvVars] = useState('');
  const [genDf, setGenDf] = useState('');
  const [autoPublish, setAutoPublish] = useState(false);
  const [busy, setBusy] = useState(false);
  const [detectBusy, setDetectBusy] = useState(false);
  const [runningId, setRunningId] = useState('');
  const [histItem, setHistItem] = useState<any>(null);

  const load = () =>
    api<any[]>('/api/deploys')
      .then((d) => setList(Array.isArray(d) ? d : []))
      .catch(() => {});

  useEffect(() => {
    load();
  }, []);

  const resetWizard = () => {
    setStep(1);
    setName('');
    setRepoUrl('');
    setBranch('main');
    setBranches([]);
    setDetected(null);
    setTargetType('dockerfile');
    setAppPort('3000');
    setDomain('');
    setComposeFile('compose.yml');
    setHealthPath('/');
    setEnvVars('');
    setGenDf('');
    setAutoPublish(false);
  };

  const fetchBranches = async () => {
    if (!repoUrl.trim()) return;
    try {
      const r = await api<any>(`/api/deploys/branches?url=${encodeURIComponent(repoUrl.trim())}`);
      setBranches(r.branches || []);
      if (r.branches?.length && !r.branches.includes(branch)) setBranch(r.branches[0]);
    } catch (e: any) {
      toast(e.message, 'err');
    }
  };

  const runDetect = async () => {
    if (!repoUrl.trim()) {
      toast('Enter a Git repository URL first', 'err');
      return;
    }
    setDetectBusy(true);
    try {
      const d = await api<any>('/api/deploys/detect', {
        method: 'POST',
        body: { repo_url: repoUrl.trim(), branch: branch.trim() || undefined } as any,
      });
      setDetected(d);
      setTargetType(d.target_type || 'dockerfile');
      if (d.port) setAppPort(String(d.port));
      if (d.compose_file) setComposeFile(d.compose_file);
      setGenDf(d.generated_dockerfile || '');
      toast(`Detected: ${d.framework}`);
      setStep(2);
    } catch (e: any) {
      toast(e.message, 'err');
    } finally {
      setDetectBusy(false);
    }
  };

  const create = async () => {
    if (!name.trim() || !repoUrl.trim()) {
      toast('Project name and repo URL are required', 'err');
      return;
    }
    setBusy(true);
    try {
      await api('/api/deploys', {
        method: 'POST',
        body: {
          name: name.trim(),
          repo_url: repoUrl.trim(),
          branch: branch.trim() || 'main',
          target_type: targetType,
          compose_file: composeFile.trim() || 'compose.yml',
          app_port: Number(appPort) || 80,
          domain: domain.trim() || undefined,
          health_path: healthPath.trim() || '/',
          env_vars: envVars.trim() || undefined,
          auto_publish: autoPublish,
          generated_dockerfile: genDf.trim() || undefined,
        } as any,
      });
      toast('Project created');
      setOpen(false);
      resetWizard();
      load();
    } catch (e: any) {
      toast(e.message, 'err');
    } finally {
      setBusy(false);
    }
  };

  const trigger = async (id: string) => {
    setRunningId(id);
    try {
      const r = await api<any>(`/api/deploys/${id}/trigger`, { method: 'POST' });
      toast(r.last_status === 'success' ? 'Deploy succeeded' : 'Deploy finished with errors', r.last_status === 'success' ? 'ok' : 'err');
      load();
    } catch (e: any) {
      toast(e.message, 'err');
    } finally {
      setRunningId('');
    }
  };

  const rollback = async (id: string) => {
    if (!confirm('Roll back this project to its previous retained image?')) return;
    setRunningId(id);
    try {
      await api(`/api/deploys/${id}/rollback`, { method: 'POST' });
      toast('Rolled back to previous image');
      load();
    } catch (e: any) {
      toast(e.message, 'err');
    } finally {
      setRunningId('');
    }
  };

  const remove = async (id: string) => {
    if (!confirm('Delete this project pipeline?')) return;
    try {
      await api(`/api/deploys/${id}`, { method: 'DELETE' });
      toast('Project removed');
      load();
    } catch (e: any) {
      toast(e.message, 'err');
    }
  };

  return (
    <div>
      <PageHeader
        title="Deployments"
        subtitle="Zero-config Git deploys with stack detection, health checks, and 1-click rollback."
        actions={
          <div className="flex items-center gap-2">
            <Button size="sm" onClick={load}><RefreshCw className="h-3.5 w-3.5" /></Button>
            <Button size="sm" variant="primary" onClick={() => { resetWizard(); setOpen(true); }}>
              <Plus className="h-3.5 w-3.5" /> New Project
            </Button>
          </div>
        }
      />

      {list.length === 0 ? (
        <Panel>
          <EmptyState
            icon={<GitBranch className="h-5 w-5" />}
            title="No projects yet"
            desc="Paste a GitHub repo URL — Carbon detects Node/Next.js/Vite, Python/FastAPI, Go, Compose, Dockerfile, or static sites."
            action={
              <Button variant="primary" onClick={() => { resetWizard(); setOpen(true); }}>
                <Plus className="h-3.5 w-3.5" /> New Project
              </Button>
            }
          />
        </Panel>
      ) : (
        <div className="grid grid-cols-1 gap-4 lg:grid-cols-2">
          {list.map((p) => (
            <Panel
              key={p.id}
              title={p.name}
              subtitle={`${p.repo_url} · ${p.branch}`}
              actions={
                <div className="flex items-center gap-1.5">
                  <Badge tone={p.last_status === 'success' ? 'ok' : p.last_status === 'failed' ? 'err' : p.last_status === 'rolled_back' ? 'warn' : 'neutral'}>
                    {p.last_status || 'never run'}
                  </Badge>
                </div>
              }
            >
              <div className="mb-3 flex flex-wrap gap-1.5 text-[11.5px]">
                <Badge>{p.target_type || 'compose'}</Badge>
                {p.app_port > 0 && <Badge tone="neutral">:{p.app_port}</Badge>}
                {p.domain && <Badge tone="neutral">{p.domain}</Badge>}
                {p.last_deploy_epoch && <span className="text-[#8f8f8f]">Last: {fmtTime(p.last_deploy_epoch)}</span>}
              </div>
              <div className="flex flex-wrap gap-2">
                <Button size="sm" variant="primary" disabled={runningId === p.id} onClick={() => trigger(p.id)}>
                  <Play className="h-3.5 w-3.5" /> {runningId === p.id ? 'Deploying…' : 'Deploy'}
                </Button>
                {p.prev_image_tag && (
                  <Button size="sm" disabled={runningId === p.id} onClick={() => rollback(p.id)}>
                    <RotateCcw className="h-3.5 w-3.5" /> Rollback
                  </Button>
                )}
                <Button size="sm" onClick={() => setHistItem(p)}>
                  <History className="h-3.5 w-3.5" /> History ({(p.history || []).length})
                </Button>
                <Button size="sm" variant="danger" onClick={() => remove(p.id)}>
                  <Trash2 className="h-3.5 w-3.5" />
                </Button>
              </div>
            </Panel>
          ))}
        </div>
      )}

      <Modal
        open={open}
        title={`New Project · Step ${step} of 3`}
        onClose={() => setOpen(false)}
        footer={
          <>
            {step > 1 && <Button onClick={() => setStep(step - 1)}>Back</Button>}
            <Button onClick={() => setOpen(false)}>Cancel</Button>
            {step < 3 ? (
              <Button variant="primary" onClick={() => setStep(step + 1)}>Next</Button>
            ) : (
              <Button variant="primary" onClick={create} disabled={busy}>{busy ? 'Creating…' : 'Create Project'}</Button>
            )}
          </>
        }
      >
        {step === 1 && (
          <div className="space-y-3">
            <label className="block">
              <span className="mb-1 block text-[12px] font-medium text-[#4d4d4d]">Project name</span>
              <input value={name} onChange={(e) => setName(e.target.value)} placeholder="my-app" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 text-[13px]" />
            </label>
            <label className="block">
              <span className="mb-1 block text-[12px] font-medium text-[#4d4d4d]">Git repository URL</span>
              <input value={repoUrl} onChange={(e) => setRepoUrl(e.target.value)} placeholder="https://github.com/you/repo.git" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12.5px]" />
            </label>
            <div className="flex items-end gap-2">
              <label className="flex-1">
                <span className="mb-1 block text-[12px] font-medium text-[#4d4d4d]">Branch</span>
                {branches.length > 0 ? (
                  <select value={branch} onChange={(e) => setBranch(e.target.value)} className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 text-[13px]">
                    {branches.map((b) => <option key={b} value={b}>{b}</option>)}
                  </select>
                ) : (
                  <input value={branch} onChange={(e) => setBranch(e.target.value)} className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 text-[13px]" />
                )}
              </label>
              <Button size="sm" onClick={fetchBranches}>Load branches</Button>
              <Button size="sm" variant="primary" onClick={runDetect} disabled={detectBusy}>
                <Sparkles className="h-3.5 w-3.5" /> {detectBusy ? 'Detecting…' : 'Detect Stack'}
              </Button>
            </div>
          </div>
        )}

        {step === 2 && (
          <div className="space-y-3">
            {detected && (
              <div className="rounded-[8px] border border-[#ebebeb] bg-[#fafafa] px-3 py-2 text-[12.5px]">
                <span className="font-medium">Detected: {detected.framework}</span>
                {detected.package_manager && <span className="ml-2 text-[#666]">({detected.package_manager})</span>}
                {(detected.warnings || []).map((w: string, i: number) => (
                  <div key={i} className="mt-1 text-[11.5px] text-[#b45309]">{w}</div>
                ))}
              </div>
            )}
            <div className="grid grid-cols-2 gap-2">
              <label className="block">
                <span className="mb-1 block text-[12px] font-medium text-[#4d4d4d]">Target type</span>
                <select value={targetType} onChange={(e) => setTargetType(e.target.value)} className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 text-[13px]">
                  <option value="dockerfile">Dockerfile / Auto</option>
                  <option value="compose">Docker Compose</option>
                  <option value="static">Static Site</option>
                </select>
              </label>
              <label className="block">
                <span className="mb-1 block text-[12px] font-medium text-[#4d4d4d]">App port</span>
                <input value={appPort} onChange={(e) => setAppPort(e.target.value)} className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12.5px]" />
              </label>
            </div>
            {targetType === 'compose' && (
              <label className="block">
                <span className="mb-1 block text-[12px] font-medium text-[#4d4d4d]">Compose file</span>
                <input value={composeFile} onChange={(e) => setComposeFile(e.target.value)} className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12.5px]" />
              </label>
            )}
            {genDf && (
              <label className="block">
                <span className="mb-1 block text-[12px] font-medium text-[#4d4d4d]">Generated Dockerfile.carbon (editable)</span>
                <textarea value={genDf} onChange={(e) => setGenDf(e.target.value)} rows={6} className="w-full rounded-[6px] border border-[#ebebeb] bg-[#fafafa] px-3 py-2 font-mono text-[11.5px]" />
              </label>
            )}
            <label className="block">
              <span className="mb-1 block text-[12px] font-medium text-[#4d4d4d]">Environment variables (write-only, 0600)</span>
              <textarea value={envVars} onChange={(e) => setEnvVars(e.target.value)} rows={3} placeholder="KEY=value" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[11.5px]" />
            </label>
          </div>
        )}

        {step === 3 && (
          <div className="space-y-3">
            <label className="block">
              <span className="mb-1 block text-[12px] font-medium text-[#4d4d4d]">Domain (optional for compose/dockerfile)</span>
              <input value={domain} onChange={(e) => setDomain(e.target.value)} placeholder="app.example.com" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12.5px]" />
            </label>
            <label className="block">
              <span className="mb-1 block text-[12px] font-medium text-[#4d4d4d]">Health check path</span>
              <input value={healthPath} onChange={(e) => setHealthPath(e.target.value)} placeholder="/" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12.5px]" />
            </label>
            <label className="flex cursor-pointer items-center gap-2 text-[12.5px]">
              <input type="checkbox" checked={autoPublish} onChange={(e) => setAutoPublish(e.target.checked)} />
              <span>Auto-publish via active exposure mode after deploy</span>
            </label>
          </div>
        )}
      </Modal>

      <Modal open={!!histItem} title={histItem ? `${histItem.name} · History & Logs` : 'History'} onClose={() => setHistItem(null)}>
        {histItem && (
          <div className="space-y-3">
            {(histItem.history || []).length === 0 ? (
              <p className="text-[12.5px] text-[#8f8f8f]">No deploy runs recorded yet.</p>
            ) : (
              <div className="space-y-1.5">
                {(histItem.history || []).map((r: any, i: number) => (
                  <div key={i} className="flex items-center justify-between rounded-[6px] border border-[#ebebeb] px-3 py-1.5 text-[12px]">
                    <div className="flex items-center gap-2">
                      <Badge tone={r.status === 'success' ? 'ok' : r.status === 'rolled_back' ? 'warn' : 'err'}>{r.status}</Badge>
                      <span>{r.note}</span>
                    </div>
                    <span className="text-[#8f8f8f]">{r.duration_secs}s · {fmtTime(r.started_epoch)}</span>
                  </div>
                ))}
              </div>
            )}
            {histItem.last_log && (
              <pre className="max-h-64 overflow-auto rounded-[8px] border border-[#ebebeb] bg-[#fafafa] p-3 font-mono text-[11px] leading-relaxed">
                {histItem.last_log}
              </pre>
            )}
          </div>
        )}
      </Modal>
    </div>
  );
}
