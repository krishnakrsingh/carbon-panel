import React, { useEffect, useRef, useState } from 'react';
import { GitBranch, History, Play, Plus, RefreshCw, RotateCcw, Sparkles, Square, TestTube, Trash2 } from 'lucide-react';
import {api, fmtTime, errMsg } from '../lib/api';
import { Badge, Button, ConfirmDialog, EmptyState, Modal, PageHeader, Panel } from '../components/UI';
import { BrandLogo } from '../components/AppLogo';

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
  const [blueGreen, setBlueGreen] = useState(false);
  const [previewEnabled, setPreviewEnabled] = useState(false);
  const [previewBaseDomain, setPreviewBaseDomain] = useState('');
  const [previewModal, setPreviewModal] = useState<{ id: string; name: string; pr: string } | null>(null);
  const [busy, setBusy] = useState(false);
  const [detectBusy, setDetectBusy] = useState(false);
  const [runningId, setRunningId] = useState('');
  const [histItem, setHistItem] = useState<any>(null);
  const [editItem, setEditItem] = useState<any>(null);
  const [keyModal, setKeyModal] = useState<{ id: string; name: string; has_key: boolean; public_key: string } | null>(null);
  const [liveLog, setLiveLog] = useState<{ id: string; name: string; lines: string[]; status: 'running' | 'done' } | null>(null);
  const esRef = useRef<EventSource | null>(null);
  const closeLive = () => {
    esRef.current?.close();
    esRef.current = null;
    setLiveLog(null);
  };
  const [confirmState, setConfirmState] = useState<{ title: string; message: string; onConfirm: () => Promise<void> } | null>(null);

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
    setBlueGreen(false);
    setPreviewEnabled(false);
    setPreviewBaseDomain('');
  };

  const fetchBranches = async () => {
    if (!repoUrl.trim()) return;
    try {
      const r = await api<any>(`/api/deploys/branches?url=${encodeURIComponent(repoUrl.trim())}`);
      setBranches(r.branches || []);
      if (r.branches?.length && !r.branches.includes(branch)) setBranch(r.branches[0]);
    } catch (e: unknown) {
      toast(errMsg(e), 'err');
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
      return true;
    } catch (e: unknown) {
      toast(errMsg(e), 'err');
      // Detection is best-effort: still let the operator configure manually
      // (for example a private repo detectable only after a deploy key).
      setStep(2);
      return false;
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
          blue_green: blueGreen,
          preview_enabled: previewEnabled,
          preview_base_domain: previewBaseDomain.trim() || undefined,
          generated_dockerfile: genDf.trim() || undefined,
        } as any,
      });
      toast('Project created');
      setOpen(false);
      resetWizard();
      load();
    } catch (e: unknown) {
      toast(errMsg(e), 'err');
    } finally {
      setBusy(false);
    }
  };

  const openLiveStream = (id: string, name: string) => {
    esRef.current?.close();
    setLiveLog({ id, name, lines: [], status: 'running' });
    const es = new EventSource(`/api/deploys/${encodeURIComponent(id)}/logs/stream`, { withCredentials: true });
    esRef.current = es;
    es.onmessage = (ev) => {
      setLiveLog((prev) => (prev && prev.id === id ? { ...prev, lines: [...prev.lines, ev.data] } : prev));
    };
    es.addEventListener('done', () => {
      es.close();
      if (esRef.current === es) esRef.current = null;
      setLiveLog((prev) => (prev && prev.id === id ? { ...prev, status: 'done' } : prev));
      setRunningId('');
      load();
    });
    es.onerror = () => {
      // Transient drops are handled by EventSource's native reconnect
      // (the server replays buffered lines + a done event). Closing here
      // used to fake-finish builds that were still running.
    };
  };

  const trigger = async (id: string, name?: string) => {
    setRunningId(id);
    try {
      await api<any>(`/api/deploys/${id}/trigger/async`, { method: 'POST' });
      openLiveStream(id, name || id);
    } catch (e: unknown) {
      toast(errMsg(e), 'err');
      setRunningId('');
    }
  };

  const cancelBuild = async (id: string) => {
    try {
      await api(`/api/deploys/${encodeURIComponent(id)}/cancel`, { method: 'POST' });
      toast('Build cancelled');
      setRunningId('');
      setLiveLog((prev) => (prev && prev.id === id ? { ...prev, status: 'done' } : prev));
      load();
    } catch (e: unknown) {
      toast(errMsg(e), 'err');
    }
  };

  const rollback = (id: string) => {
    setConfirmState({
      title: 'Rollback project',
      message: 'Roll back this project to its previous retained image?',
      onConfirm: async () => {
        setRunningId(id);
        try {
          await api(`/api/deploys/${id}/rollback`, { method: 'POST' });
          toast('Rolled back to previous image');
          load();
        } catch (e: unknown) {
          toast(errMsg(e), 'err');
        } finally {
          setRunningId('');
        }
      },
    });
  };

  const remove = (id: string) => {
    setConfirmState({
      title: 'Delete project pipeline',
      message: 'Delete this project pipeline? Deployed containers stay running until removed.',
      onConfirm: async () => {
        try {
          await api(`/api/deploys/${id}`, { method: 'DELETE' });
          toast('Project removed');
          load();
        } catch (e: unknown) {
          toast(errMsg(e), 'err');
        }
      },
    });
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
              <div className="mb-3 flex flex-wrap items-center gap-1.5 text-[11.5px]">
                <BrandLogo name={p.target_type || 'compose'} size="xs" />
                <Badge>{p.target_type || 'compose'}</Badge>
                {p.app_port > 0 && <Badge tone="neutral">:{p.app_port}</Badge>}
                {p.domain && <Badge tone="neutral">{p.domain}</Badge>}
                {p.last_deploy_epoch && <span className="text-[#8f8f8f]">Last: {fmtTime(p.last_deploy_epoch)}</span>}
              </div>
              <div className="flex flex-wrap gap-2">
                <Button size="sm" variant="primary" disabled={runningId === p.id} onClick={() => trigger(p.id, p.name)}>
                  <Play className="h-3.5 w-3.5" /> {runningId === p.id ? 'Deploying…' : 'Deploy'}
                </Button>
                {runningId === p.id && (
                  <Button size="sm" variant="danger" onClick={() => cancelBuild(p.id)}>
                    <Square className="h-3 w-3" /> Cancel
                  </Button>
                )}
                <Button size="sm" onClick={() => openLiveStream(p.id, p.name)}>Live Logs</Button>
                {p.preview_enabled && (
                  <Button size="sm" onClick={() => setPreviewModal({ id: p.id, name: p.name, pr: '' })} title="Deploy or tear down a PR preview">
                    <TestTube className="h-3.5 w-3.5" /> Preview
                  </Button>
                )}
                {p.prev_image_tag && (
                  <Button size="sm" disabled={runningId === p.id} onClick={() => rollback(p.id)}>
                    <RotateCcw className="h-3.5 w-3.5" /> Rollback
                  </Button>
                )}
                <Button size="sm" onClick={() => setEditItem({ ...p })}>Edit</Button>
                <Button
                  size="sm"
                  onClick={async () => {
                    try {
                      const r = await api<any>(`/api/deploys/${encodeURIComponent(p.id)}/deploy-key`);
                      setKeyModal({ id: p.id, name: p.name, has_key: !!r.has_key, public_key: r.public_key || '' });
                    } catch (e: unknown) { toast(errMsg(e), 'err'); }
                  }}
                >
                  Deploy Key
                </Button>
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
              <Button variant="primary" disabled={detectBusy} onClick={() => (step === 1 ? void runDetect() : setStep(step + 1))}>{step === 1 && detectBusy ? 'Detecting…' : 'Next'}</Button>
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
              <input value={repoUrl} onChange={(e) => setRepoUrl(e.target.value)} onBlur={fetchBranches} placeholder="https://github.com/you/repo.git" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12.5px]" />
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
            {!detected && (
              <div className="rounded-[8px] border border-[#fef3c7] bg-[#fffbeb] px-3 py-2 text-[12.5px] text-[#92400e]">
                Auto-detection didn't run or failed — configure the target manually below. If this is a private repo, create the project, add a deploy key, then deploy.
              </div>
            )}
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
            <label className="flex cursor-pointer items-start gap-2 text-[12.5px]">
              <input type="checkbox" checked={blueGreen} onChange={(e) => setBlueGreen(e.target.checked)} className="mt-0.5" />
              <span>Zero-downtime blue/green deploys (Dockerfile target + domain required): build beside the live release, health-check, flip the upstream, then drain the old container.</span>
            </label>
            <label className="flex cursor-pointer items-start gap-2 text-[12.5px]">
              <input type="checkbox" checked={previewEnabled} onChange={(e) => setPreviewEnabled(e.target.checked)} className="mt-0.5" />
              <span>PR preview deployments (Dockerfile target): ephemeral preview per pull request at <span className="font-mono">pr-&lt;n&gt;.&lt;base&gt;</span>, torn down when the PR closes. Configure the pipeline webhook URL in GitHub repo settings.</span>
            </label>
            {previewEnabled && (
              <label className="block">
                <span className="mb-1 block text-[12px] font-medium text-[#4d4d4d]">Preview base domain (optional; defaults to the app domain)</span>
                <input value={previewBaseDomain} onChange={(e) => setPreviewBaseDomain(e.target.value)} placeholder="app.example.com" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12.5px]" />
              </label>
            )}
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
                    <div className="min-w-0 flex items-center gap-2">
                      <Badge tone={r.status === 'success' ? 'ok' : r.status === 'rolled_back' ? 'warn' : 'err'}>{r.status}</Badge>
                      <div className="min-w-0">
                        <div className="truncate">{r.commit_message || r.note}</div>
                        {r.commit && <div className="font-mono text-[10.5px] text-[#8f8f8f]">{r.commit}</div>}
                      </div>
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
      <Modal
        open={!!liveLog}
        title={liveLog ? `${liveLog.name} · Live Build Logs` : 'Live Build Logs'}
        wide
        onClose={closeLive}
        footer={
          <>
            {liveLog && (
              <Button onClick={() => { navigator.clipboard.writeText(liveLog.lines.join('\n')); toast('Logs copied'); }}>
                Copy Logs
              </Button>
            )}
            <Button variant="primary" onClick={closeLive}>Close</Button>
          </>
        }
      >
        {liveLog && (
          <div className="space-y-2">
            <div className="flex items-center justify-between text-[12px]">
              <div className="flex items-center gap-2">
                <Badge tone={liveLog.status === 'running' ? 'warn' : 'ok'}>
                  {liveLog.status === 'running' ? 'Streaming live…' : 'Stream finished'}
                </Badge>
                {liveLog.status === 'running' && (
                  <Button size="sm" variant="danger" onClick={() => cancelBuild(liveLog.id)}>
                    <Square className="h-3 w-3" /> Cancel Build
                  </Button>
                )}
              </div>
              <span className="font-mono text-[11px] text-[#8f8f8f]">{liveLog.lines.length} lines</span>
            </div>
            <pre className="max-h-[420px] overflow-auto rounded-[8px] border border-[#ebebeb] bg-[#111] p-3 font-mono text-[11.5px] leading-relaxed text-[#eaeaea]">
              {liveLog.lines.join('\n') || 'Waiting for build output…'}
            </pre>
          </div>
        )}
      </Modal>
      <Modal
        open={!!editItem}
        title={editItem ? `Edit ${editItem.name}` : 'Edit Project'}
        onClose={() => setEditItem(null)}
        footer={
          <>
            <Button onClick={() => setEditItem(null)}>Cancel</Button>
            <Button
              variant="primary"
              onClick={async () => {
                if (!editItem) return;
                try {
                  await api(`/api/deploys/${editItem.id}`, {
                    method: 'PUT',
                    body: {
                      name: editItem.name,
                      branch: editItem.branch,
                      app_port: Number(editItem.app_port) || 80,
                      domain: editItem.domain || '',
                      health_path: editItem.health_path || '/',
                      env_vars: editItem.env_vars || '',
                      auto_publish: !!editItem.auto_publish,
                      blue_green: !!editItem.blue_green,
                      preview_enabled: !!editItem.preview_enabled,
                      preview_base_domain: editItem.preview_base_domain || '',
                    } as any,
                  });
                  toast('Project updated');
                  setEditItem(null);
                  load();
                } catch (e: unknown) { toast(errMsg(e), 'err'); }
              }}
            >
              Save Changes
            </Button>
          </>
        }
      >
        {editItem && (
          <div className="space-y-3">
            <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
              <label className="block"><span className="mb-1 block text-[12px] font-medium text-[#4d4d4d]">Project name</span><input value={editItem.name} onChange={(e) => setEditItem({ ...editItem, name: e.target.value })} className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-1.5 text-[13px]" /></label>
              <label className="block"><span className="mb-1 block text-[12px] font-medium text-[#4d4d4d]">Branch</span><input value={editItem.branch} onChange={(e) => setEditItem({ ...editItem, branch: e.target.value })} className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-1.5 font-mono text-[13px]" /></label>
            </div>
            <div className="grid grid-cols-1 gap-3 sm:grid-cols-3">
              <label className="block"><span className="mb-1 block text-[12px] font-medium text-[#4d4d4d]">App port</span><input type="number" value={editItem.app_port} onChange={(e) => setEditItem({ ...editItem, app_port: e.target.value })} className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-1.5 font-mono text-[13px]" /></label>
              <label className="block sm:col-span-2"><span className="mb-1 block text-[12px] font-medium text-[#4d4d4d]">Domain</span><input value={editItem.domain || ''} onChange={(e) => setEditItem({ ...editItem, domain: e.target.value })} placeholder="app.example.com" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-1.5 font-mono text-[13px]" /></label>
            </div>
            <label className="block"><span className="mb-1 block text-[12px] font-medium text-[#4d4d4d]">Health check path</span><input value={editItem.health_path || '/'} onChange={(e) => setEditItem({ ...editItem, health_path: e.target.value })} className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-1.5 font-mono text-[13px]" /></label>
            <label className="block"><span className="mb-1 block text-[12px] font-medium text-[#4d4d4d]">Environment variables (KEY=VALUE per line; values are hidden — a blank value keeps the stored secret)</span><textarea rows={4} value={editItem.env_vars || ''} onChange={(e) => setEditItem({ ...editItem, env_vars: e.target.value })} className="w-full rounded-[6px] border border-[#ebebeb] bg-[#fafafa] p-2.5 font-mono text-[12px]" /></label>
            <label className="flex items-center gap-2 text-[12.5px] text-[#4d4d4d]">
              <input type="checkbox" checked={!!editItem.auto_publish} onChange={(e) => setEditItem({ ...editItem, auto_publish: e.target.checked })} />
              Auto-publish domain after deploy
            </label>
            <label className="flex items-center gap-2 text-[12.5px] text-[#4d4d4d]">
              <input type="checkbox" checked={!!editItem.blue_green} onChange={(e) => setEditItem({ ...editItem, blue_green: e.target.checked })} />
              Zero-downtime blue/green deploys (Dockerfile target + domain required)
            </label>
            <label className="flex items-center gap-2 text-[12.5px] text-[#4d4d4d]">
              <input type="checkbox" checked={!!editItem.preview_enabled} onChange={(e) => setEditItem({ ...editItem, preview_enabled: e.target.checked })} />
              PR preview deployments (Dockerfile target)
            </label>
            {!!editItem.preview_enabled && (
              <label className="block"><span className="mb-1 block text-[12px] font-medium text-[#4d4d4d]">Preview base domain (optional)</span><input value={editItem.preview_base_domain || ''} onChange={(e) => setEditItem({ ...editItem, preview_base_domain: e.target.value })} placeholder="app.example.com" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-1.5 font-mono text-[13px]" /></label>
            )}
          </div>
        )}
      </Modal>

      <Modal
        open={!!previewModal}
        title={previewModal ? `PR Preview - ${previewModal.name}` : 'PR Preview'}
        onClose={() => setPreviewModal(null)}
        footer={
          <>
            <Button onClick={() => setPreviewModal(null)}>Close</Button>
            <Button variant="danger" disabled={!previewModal?.pr} onClick={async () => {
              if (!previewModal) return;
              try {
                await api(`/api/deploys/${encodeURIComponent(previewModal.id)}/preview`, { method: 'POST', body: { pr_number: Number(previewModal.pr), action: 'down' } as any });
                toast(`Preview for PR #${previewModal.pr} torn down`);
                setPreviewModal(null);
                load();
              } catch (e: unknown) { toast(errMsg(e), 'err'); }
            }}>Tear Down</Button>
            <Button variant="primary" disabled={!previewModal?.pr} onClick={async () => {
              if (!previewModal) return;
              try {
                const r = await api<any>(`/api/deploys/${encodeURIComponent(previewModal.id)}/preview`, { method: 'POST', body: { pr_number: Number(previewModal.pr) } as any });
                toast(`Preview live at https://${r.domain}`);
                setPreviewModal(null);
                load();
              } catch (e: unknown) { toast(errMsg(e), 'err'); }
            }}>Deploy Preview</Button>
          </>
        }
      >
        {previewModal && (
          <label className="block">
            <span className="mb-1.5 block text-[12px] font-medium text-[#4d4d4d]">Pull request number</span>
            <input
              autoFocus
              type="number"
              min={1}
              value={previewModal.pr}
              onChange={(e) => setPreviewModal({ ...previewModal, pr: e.target.value })}
              placeholder="7"
              className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[13px] outline-none focus:border-[#171717]"
            />
            <span className="mt-1.5 block text-[11.5px] text-[#8f8f8f]">Builds the PR branch into an ephemeral container at pr-&lt;n&gt;.&lt;base-domain&gt;. Webhook events drive the same lifecycle automatically when previews are enabled.</span>
          </label>
        )}
      </Modal>

      <Modal
        open={!!keyModal}
        title={keyModal ? `SSH Deploy Key · ${keyModal.name}` : 'SSH Deploy Key'}
        onClose={() => setKeyModal(null)}
        footer={
          <>
            {keyModal?.has_key && (
              <Button
                variant="danger"
                onClick={async () => {
                  try {
                    await api(`/api/deploys/${encodeURIComponent(keyModal.id)}/deploy-key`, { method: 'DELETE' });
                    setKeyModal({ ...keyModal, has_key: false, public_key: '' });
                    toast('Deploy key deleted');
                  } catch (e: unknown) { toast(errMsg(e), 'err'); }
                }}
              >
                Revoke Key
              </Button>
            )}
            <Button onClick={() => setKeyModal(null)}>Close</Button>
            <Button
              variant="primary"
              onClick={async () => {
                if (!keyModal) return;
                try {
                  const r = await api<any>(`/api/deploys/${encodeURIComponent(keyModal.id)}/deploy-key`, { method: 'POST' });
                  setKeyModal({ ...keyModal, has_key: true, public_key: r.public_key || '' });
                  toast('Generated ed25519 deploy key');
                } catch (e: unknown) { toast(errMsg(e), 'err'); }
              }}
            >
              {keyModal?.has_key ? 'Regenerate Key' : 'Generate Key'}
            </Button>
          </>
        }
      >
        {keyModal && (
          <div className="space-y-3 text-[12.5px]">
            <p className="text-[#666]">
              Paste this public key into <strong>GitHub → Repo Settings → Deploy keys</strong> to pull private repositories over SSH. The private key is stored with <span className="font-mono">0600</span> permissions on the server.
            </p>
            {keyModal.has_key ? (
              <div className="space-y-2">
                <pre className="overflow-x-auto whitespace-pre-wrap break-all rounded-[8px] border border-[#ebebeb] bg-[#fafafa] p-3 font-mono text-[11.5px] text-[#171717]">
                  {keyModal.public_key}
                </pre>
                <Button
                  size="sm"
                  onClick={() => { navigator.clipboard.writeText(keyModal.public_key).catch(() => {}); toast('Public key copied'); }}
                >
                  Copy Public Key
                </Button>
              </div>
            ) : (
              <div className="rounded-[8px] border border-dashed border-[#d4d4d4] p-4 text-center text-[#8f8f8f]">
                No deploy key generated for this project yet.
              </div>
            )}
          </div>
        )}
      </Modal>

      <ConfirmDialog
        open={!!confirmState}
        title={confirmState?.title || ''}
        message={confirmState?.message || ''}
        confirmLabel="Confirm"
        onConfirm={async () => { if (confirmState) await confirmState.onConfirm(); }}
        onClose={() => setConfirmState(null)}
      />
    </div>
  );
}
