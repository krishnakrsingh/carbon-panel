import { useEffect, useRef, useState } from 'react';
import {
  ChevronRight,
  GitBranch,
  Play,
  Plus,
  RefreshCw,
  RotateCcw,
  Sparkles,
} from 'lucide-react';
import { errMsg, fmtTime } from '../lib/api';
import {
  deploysApi,
  type DeployPipeline,
  type DetectResult,
} from '../features/deploys/api';
import { type GitHubRepo } from '../features/deploys/githubApi';
import { GitHubPanel } from '../features/deploys/GitHubPanel';
import { ProjectDetailView } from '../features/deploys/ProjectDetailView';
import {
  DeployHistoryModal,
  DeployKeyModal,
  LiveBuildLogModal,
  PreviewModal,
} from '../features/deploys/DeployModals';
import {
  Badge,
  Button,
  Callout,
  ConfirmDialog,
  EmptyState,
  FilterBar,
  Modal,
  PageHeader,
  Panel,
  StatusDot,
} from '../components/UI';
import { BrandLogo } from '../components/AppLogo';

export function ProjectsPage({ toast }: { toast: (m: string, k?: 'ok' | 'err' | 'warn') => void }) {
  const [list, setList] = useState<DeployPipeline[]>([]);
  const [query, setQuery] = useState('');
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [open, setOpen] = useState(false);
  const [step, setStep] = useState(1);
  const [name, setName] = useState('');
  const [repoUrl, setRepoUrl] = useState('');
  const [branch, setBranch] = useState('main');
  const [branches, setBranches] = useState<string[]>([]);
  const [detected, setDetected] = useState<DetectResult | null>(null);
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
  const [histItem, setHistItem] = useState<DeployPipeline | null>(null);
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
    deploysApi
      .list()
      .then((d) => setList(Array.isArray(d) ? d : []))
      .catch(() => {});

  useEffect(() => {
    load();
    return () => {
      esRef.current?.close();
    };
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
      const r = await deploysApi.listBranches(repoUrl.trim());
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
      const d = await deploysApi.detect(repoUrl.trim(), branch.trim() || undefined);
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
      const created = await deploysApi.create({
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
      });
      toast('Project created');
      setOpen(false);
      resetWizard();
      await load();
      if (created?.id) setSelectedId(created.id);
    } catch (e: unknown) {
      toast(errMsg(e), 'err');
    } finally {
      setBusy(false);
    }
  };

  const openLiveStream = (id: string, pname: string) => {
    esRef.current?.close();
    setLiveLog({ id, name: pname, lines: [], status: 'running' });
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
      // EventSource reconnects natively.
    };
  };

  const trigger = async (id: string, pname?: string) => {
    setRunningId(id);
    try {
      await deploysApi.triggerAsync(id);
      openLiveStream(id, pname || id);
    } catch (e: unknown) {
      toast(errMsg(e), 'err');
      setRunningId('');
    }
  };

  const cancelBuild = async (id: string) => {
    try {
      await deploysApi.cancel(id);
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
          await deploysApi.rollback(id);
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
          await deploysApi.remove(id);
          toast('Project removed');
          if (selectedId === id) setSelectedId(null);
          load();
        } catch (e: unknown) {
          toast(errMsg(e), 'err');
        }
      },
    });
  };

  const selectedProject = selectedId ? list.find((p) => p.id === selectedId) ?? null : null;
  const filtered = list.filter((p) => {
    const q = query.trim().toLowerCase();
    if (!q) return true;
    return `${p.name} ${p.repo_url} ${p.domain || ''} ${p.branch}`.toLowerCase().includes(q);
  });

  if (selectedProject) {
    return (
      <>
        <ProjectDetailView
          project={selectedProject}
          running={runningId === selectedProject.id}
          liveLines={liveLog?.id === selectedProject.id ? liveLog.lines : []}
          liveStatus={liveLog?.id === selectedProject.id ? liveLog.status : 'idle'}
          onBack={() => setSelectedId(null)}
          onDeploy={() => void trigger(selectedProject.id, selectedProject.name)}
          onCancel={() => void cancelBuild(selectedProject.id)}
          onOpenLogs={() => openLiveStream(selectedProject.id, selectedProject.name)}
          onRollback={() => rollback(selectedProject.id)}
          onPreview={() => setPreviewModal({ id: selectedProject.id, name: selectedProject.name, pr: '' })}
          onOpenDeployKey={async () => {
            try {
              const r = await deploysApi.getDeployKey(selectedProject.id);
              setKeyModal({
                id: selectedProject.id,
                name: selectedProject.name,
                has_key: !!r.has_key,
                public_key: r.public_key || '',
              });
            } catch (e: unknown) {
              toast(errMsg(e), 'err');
            }
          }}
          onRemove={() => remove(selectedProject.id)}
          onSaved={load}
          toast={toast}
        />

        <PreviewModal previewModal={previewModal} setPreviewModal={setPreviewModal} onReload={load} toast={toast} />
        <DeployKeyModal keyModal={keyModal} setKeyModal={setKeyModal} toast={toast} />
        <ConfirmDialog
          open={!!confirmState}
          title={confirmState?.title || ''}
          message={confirmState?.message || ''}
          confirmLabel="Confirm"
          onConfirm={async () => {
            if (confirmState) await confirmState.onConfirm();
          }}
          onClose={() => setConfirmState(null)}
        />
      </>
    );
  }

  return (
    <div className="space-y-4">
      <PageHeader
        title="Projects"
        subtitle="Unified Git deploy workspaces — logs, env, domains, previews, and rollback in one view."
        actions={
          <>
            <FilterBar
              query={query}
              onQueryChange={setQuery}
              placeholder="Filter projects…"
            />
            <Button size="sm" onClick={load} aria-label="Refresh projects">
              <RefreshCw className="h-3.5 w-3.5" />
            </Button>
            <Button size="sm" variant="primary" onClick={() => { resetWizard(); setOpen(true); }}>
              <Plus className="h-3.5 w-3.5" /> New Project
            </Button>
          </>
        }
      />

      <GitHubPanel
        toast={toast}
        onPickRepo={(repo: GitHubRepo) => {
          resetWizard();
          setName(repo.name);
          setRepoUrl(repo.clone_url);
          setBranch(repo.default_branch || 'main');
          setOpen(true);
        }}
      />

      {filtered.length === 0 ? (
        <Panel>
          <EmptyState
            icon={<GitBranch className="h-5 w-5" />}
            title={list.length === 0 ? 'No projects yet' : 'No matching projects'}
            desc={
              list.length === 0
                ? 'Paste a Git repo URL — Carbon detects Node/Next.js/Vite, static sites, Compose, or Dockerfile stacks.'
                : 'Try clearing your search filter.'
            }
            action={
              list.length === 0 ? (
                <Button variant="primary" onClick={() => { resetWizard(); setOpen(true); }}>
                  <Plus className="h-3.5 w-3.5" /> New Project
                </Button>
              ) : undefined
            }
          />
        </Panel>
      ) : (
        <div className="grid grid-cols-1 gap-3 lg:grid-cols-2">
          {filtered.map((p) => (
            <div
              key={p.id}
              className="group rounded-[10px] border border-line bg-surface p-4 transition-colors hover:border-line-strong"
            >
              <div className="flex items-start justify-between gap-3">
                <button
                  type="button"
                  onClick={() => setSelectedId(p.id)}
                  className="flex min-w-0 flex-1 items-start gap-3 text-left"
                >
                  <div className="mt-0.5 flex h-9 w-9 shrink-0 items-center justify-center rounded-[8px] border border-line bg-surface-muted">
                    <BrandLogo name={p.target_type || 'compose'} size="xs" />
                  </div>
                  <div className="min-w-0 flex-1">
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="truncate text-[14px] font-semibold text-fg group-hover:text-accent">
                        {p.name}
                      </span>
                      <Badge
                        tone={
                          p.last_status === 'success'
                            ? 'ok'
                            : p.last_status === 'failed'
                              ? 'err'
                              : p.last_status === 'rolled_back'
                                ? 'warn'
                                : 'neutral'
                        }
                      >
                        <StatusDot
                          active={p.last_status === 'success'}
                          warn={p.last_status === 'rolled_back'}
                          danger={p.last_status === 'failed'}
                          pulse={runningId === p.id}
                        />
                        {runningId === p.id ? 'deploying' : p.last_status || 'never run'}
                      </Badge>
                    </div>
                    <p className="mt-1 truncate font-mono text-[11.5px] text-fg-muted">
                      {p.domain || p.repo_url}
                    </p>
                  </div>
                </button>
                <button
                  type="button"
                  onClick={() => setSelectedId(p.id)}
                  aria-label={`Open ${p.name}`}
                  className="rounded-[6px] p-1 text-fg-faint hover:bg-surface-hover hover:text-fg"
                >
                  <ChevronRight className="h-4 w-4" />
                </button>
              </div>

              <div className="mt-3 flex flex-wrap items-center justify-between gap-2 border-t border-line pt-3">
                <div className="flex flex-wrap items-center gap-1.5 text-[11px] text-fg-muted">
                  <Badge>{p.branch}</Badge>
                  <Badge>{p.target_type || 'compose'}</Badge>
                  {p.app_port > 0 && <Badge>:{p.app_port}</Badge>}
                  {p.last_deploy_epoch && (
                    <span className="font-mono tabular-nums">{fmtTime(p.last_deploy_epoch)}</span>
                  )}
                </div>
                <div className="flex items-center gap-1.5">
                  {p.prev_image_tag && (
                    <Button size="sm" disabled={runningId === p.id} onClick={() => rollback(p.id)}>
                      <RotateCcw className="h-3.5 w-3.5" />
                    </Button>
                  )}
                  <Button size="sm" onClick={() => setSelectedId(p.id)}>
                    Open
                  </Button>
                  <Button
                    size="sm"
                    variant="primary"
                    disabled={runningId === p.id}
                    onClick={() => void trigger(p.id, p.name)}
                  >
                    <Play className="h-3.5 w-3.5" /> Deploy
                  </Button>
                </div>
              </div>
            </div>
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
              <Button
                variant="primary"
                disabled={detectBusy}
                onClick={() => (step === 1 ? void runDetect() : setStep(step + 1))}
              >
                {step === 1 && detectBusy ? 'Detecting…' : 'Next'}
              </Button>
            ) : (
              <Button variant="primary" onClick={create} disabled={busy}>
                {busy ? 'Creating…' : 'Create Project'}
              </Button>
            )}
          </>
        }
      >
        {step === 1 && (
          <div className="space-y-3">
            <label className="block">
              <span className="mb-1 block text-[12px] font-medium text-fg-secondary">Project name</span>
              <input
                value={name}
                onChange={(e) => setName(e.target.value)}
                placeholder="my-app"
                className="w-full rounded-[6px] border border-line bg-surface-muted px-3 py-2 text-[13px] text-fg outline-none focus:border-line-strong"
              />
            </label>
            <label className="block">
              <span className="mb-1 block text-[12px] font-medium text-fg-secondary">Git repository URL</span>
              <input
                value={repoUrl}
                onChange={(e) => setRepoUrl(e.target.value)}
                onBlur={fetchBranches}
                placeholder="https://github.com/you/repo.git"
                className="w-full rounded-[6px] border border-line bg-surface-muted px-3 py-2 font-mono text-[12.5px] text-fg outline-none focus:border-line-strong"
              />
            </label>
            <div className="flex items-end gap-2">
              <label className="flex-1">
                <span className="mb-1 block text-[12px] font-medium text-fg-secondary">Branch</span>
                {branches.length > 0 ? (
                  <select
                    value={branch}
                    onChange={(e) => setBranch(e.target.value)}
                    className="w-full rounded-[6px] border border-line bg-surface-muted px-3 py-2 text-[13px] text-fg outline-none focus:border-line-strong"
                  >
                    {branches.map((b) => (
                      <option key={b} value={b}>
                        {b}
                      </option>
                    ))}
                  </select>
                ) : (
                  <input
                    value={branch}
                    onChange={(e) => setBranch(e.target.value)}
                    className="w-full rounded-[6px] border border-line bg-surface-muted px-3 py-2 text-[13px] text-fg outline-none focus:border-line-strong"
                  />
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
              <Callout tone="warn">
                Auto-detection did not run or failed — configure the target manually below. For private repos, create the project, add a deploy key, then deploy.
              </Callout>
            )}
            {detected && (
              <Callout tone="info">
                <span className="font-semibold text-fg">Detected: {detected.framework}</span>
                {detected.package_manager && <span className="ml-2 text-fg-muted">({detected.package_manager})</span>}
                {(detected.warnings || []).map((w: string, i: number) => (
                  <div key={i} className="mt-1 text-[11.5px] text-warn">{w}</div>
                ))}
              </Callout>
            )}
            <div className="grid grid-cols-2 gap-2">
              <label className="block">
                <span className="mb-1 block text-[12px] font-medium text-fg-secondary">Target type</span>
                <select
                  value={targetType}
                  onChange={(e) => setTargetType(e.target.value)}
                  className="w-full rounded-[6px] border border-line bg-surface-muted px-3 py-2 text-[13px] text-fg outline-none focus:border-line-strong"
                >
                  <option value="dockerfile">Dockerfile / Auto</option>
                  <option value="compose">Docker Compose</option>
                  <option value="static">Static Site</option>
                </select>
              </label>
              <label className="block">
                <span className="mb-1 block text-[12px] font-medium text-fg-secondary">App port</span>
                <input
                  value={appPort}
                  onChange={(e) => setAppPort(e.target.value)}
                  className="w-full rounded-[6px] border border-line bg-surface-muted px-3 py-2 font-mono text-[12.5px] text-fg outline-none focus:border-line-strong"
                />
              </label>
            </div>
            {targetType === 'compose' && (
              <label className="block">
                <span className="mb-1 block text-[12px] font-medium text-fg-secondary">Compose file</span>
                <input
                  value={composeFile}
                  onChange={(e) => setComposeFile(e.target.value)}
                  className="w-full rounded-[6px] border border-line bg-surface-muted px-3 py-2 font-mono text-[12.5px] text-fg outline-none focus:border-line-strong"
                />
              </label>
            )}
            {genDf && (
              <label className="block">
                <span className="mb-1 block text-[12px] font-medium text-fg-secondary">Generated Dockerfile.carbon (editable)</span>
                <textarea
                  value={genDf}
                  onChange={(e) => setGenDf(e.target.value)}
                  rows={6}
                  className="w-full rounded-[6px] border border-line bg-surface-muted px-3 py-2 font-mono text-[11.5px] text-fg outline-none focus:border-line-strong"
                />
              </label>
            )}
            <label className="block">
              <span className="mb-1 block text-[12px] font-medium text-fg-secondary">Environment variables (write-only, 0600)</span>
              <textarea
                value={envVars}
                onChange={(e) => setEnvVars(e.target.value)}
                rows={3}
                placeholder="KEY=value"
                className="w-full rounded-[6px] border border-line bg-surface-muted px-3 py-2 font-mono text-[11.5px] text-fg outline-none focus:border-line-strong"
              />
            </label>
          </div>
        )}

        {step === 3 && (
          <div className="space-y-3">
            <label className="block">
              <span className="mb-1 block text-[12px] font-medium text-fg-secondary">Domain (optional)</span>
              <input
                value={domain}
                onChange={(e) => setDomain(e.target.value)}
                placeholder="app.example.com"
                className="w-full rounded-[6px] border border-line bg-surface-muted px-3 py-2 font-mono text-[12.5px] text-fg outline-none focus:border-line-strong"
              />
            </label>
            <label className="block">
              <span className="mb-1 block text-[12px] font-medium text-fg-secondary">Health check path</span>
              <input
                value={healthPath}
                onChange={(e) => setHealthPath(e.target.value)}
                placeholder="/"
                className="w-full rounded-[6px] border border-line bg-surface-muted px-3 py-2 font-mono text-[12.5px] text-fg outline-none focus:border-line-strong"
              />
            </label>
            <label className="flex cursor-pointer items-center gap-2 text-[12.5px] text-fg-secondary">
              <input type="checkbox" checked={autoPublish} onChange={(e) => setAutoPublish(e.target.checked)} />
              <span>Auto-publish via active exposure mode after deploy</span>
            </label>
            <label className="flex cursor-pointer items-start gap-2 text-[12.5px] text-fg-secondary">
              <input
                type="checkbox"
                checked={blueGreen}
                onChange={(e) => setBlueGreen(e.target.checked)}
                className="mt-0.5"
              />
              <span>Zero-downtime blue/green deploys (Dockerfile target + domain required).</span>
            </label>
            <label className="flex cursor-pointer items-start gap-2 text-[12.5px] text-fg-secondary">
              <input
                type="checkbox"
                checked={previewEnabled}
                onChange={(e) => setPreviewEnabled(e.target.checked)}
                className="mt-0.5"
              />
              <span>PR preview deployments (ephemeral preview per PR at <code className="font-mono">pr-&lt;n&gt;.&lt;base&gt;</code>).</span>
            </label>
            {previewEnabled && (
              <label className="block">
                <span className="mb-1 block text-[12px] font-medium text-fg-secondary">Preview base domain (optional)</span>
                <input
                  value={previewBaseDomain}
                  onChange={(e) => setPreviewBaseDomain(e.target.value)}
                  placeholder="app.example.com"
                  className="w-full rounded-[6px] border border-line bg-surface-muted px-3 py-2 font-mono text-[12.5px] text-fg outline-none focus:border-line-strong"
                />
              </label>
            )}
          </div>
        )}
      </Modal>

      <DeployHistoryModal histItem={histItem} onClose={() => setHistItem(null)} />
      <LiveBuildLogModal liveLog={liveLog} onCancel={cancelBuild} onClose={closeLive} toast={toast} />
      <PreviewModal previewModal={previewModal} setPreviewModal={setPreviewModal} onReload={load} toast={toast} />
      <DeployKeyModal keyModal={keyModal} setKeyModal={setKeyModal} toast={toast} />
      <ConfirmDialog
        open={!!confirmState}
        title={confirmState?.title || ''}
        message={confirmState?.message || ''}
        confirmLabel="Confirm"
        onConfirm={async () => {
          if (confirmState) await confirmState.onConfirm();
        }}
        onClose={() => setConfirmState(null)}
      />
    </div>
  );
}
