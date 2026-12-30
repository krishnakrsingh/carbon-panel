import React, { useEffect, useRef, useState } from 'react';
import { Check, ExternalLink, GitBranch, KeyRound, Link2, Lock, RefreshCw, Sparkles, Unlink } from 'lucide-react';
import { errMsg } from '../../lib/api';
import { Badge, Button, Panel } from '../../components/UI';
import {
  githubApi,
  type GitHubAppStatus,
  type GitHubDeviceStart,
  type GitHubRepo,
  type GitHubStatus,
} from './githubApi';

const PREFILLED_PAT_URL =
  'https://github.com/settings/tokens/new?description=Carbon+Panel&scopes=repo,admin:repo_hook,read:org';

export function GitHubPanel({
  toast,
  onStatusChange,
  onPickRepo,
}: {
  toast: (m: string, k?: 'ok' | 'err') => void;
  onStatusChange?: (s: GitHubStatus) => void;
  onPickRepo?: (repo: GitHubRepo) => void;
}) {
  const [status, setStatus] = useState<GitHubStatus | null>(null);
  const [appStatus, setAppStatus] = useState<GitHubAppStatus | null>(null);
  const [mode, setMode] = useState<'app' | 'device' | 'token'>('app');
  const [token, setToken] = useState('');
  const [clientId, setClientId] = useState('');
  const [device, setDevice] = useState<GitHubDeviceStart | null>(null);
  const [busy, setBusy] = useState(false);
  const [repos, setRepos] = useState<GitHubRepo[]>([]);
  const [search, setSearch] = useState('');
  const [showRepos, setShowRepos] = useState(false);
  const pollRef = useRef<number | null>(null);

  const stopPolling = () => {
    if (pollRef.current !== null) {
      window.clearInterval(pollRef.current);
      pollRef.current = null;
    }
  };

  useEffect(() => () => stopPolling(), []);

  const load = async () => {
    try {
      const [s, a] = await Promise.all([
        githubApi.getStatus(),
        githubApi.getAppStatus().catch(() => ({ configured: false } as GitHubAppStatus)),
      ]);
      setStatus(s);
      setAppStatus(a);
      onStatusChange?.(s);
      if (s.connected) {
        const r = await githubApi.listRepos(search, 30).catch(() => ({ repos: [] as GitHubRepo[] }));
        setRepos(r.repos || []);
      } else {
        setRepos([]);
      }
    } catch {
      /* ignore initial error */
    }
  };

  useEffect(() => {
    load();
    const params = new URLSearchParams(window.location.search);
    const gh = params.get('github');
    if (gh === 'connected') {
      toast('GitHub App connected!');
    } else if (gh && gh.endsWith('_error')) {
      toast(`GitHub App setup issue: ${gh}`, 'err');
    }
    if (gh) {
      params.delete('github');
      const next = `${window.location.pathname}${params.toString() ? `?${params.toString()}` : ''}`;
      window.history.replaceState({}, '', next);
    }
  }, []);

  const onConnected = async (s: GitHubStatus) => {
    stopPolling();
    setDevice(null);
    setToken('');
    setStatus(s);
    onStatusChange?.(s);
    toast(`Connected GitHub @${s.username}`);
    const r = await githubApi.listRepos('', 30).catch(() => ({ repos: [] as GitHubRepo[] }));
    setRepos(r.repos || []);
    setShowRepos(true);
  };

  const launchOneClickApp = async () => {
    setBusy(true);
    try {
      const m = await githubApi.getAppManifest();
      const form = document.createElement('form');
      form.method = 'POST';
      form.action = m.action_url;
      const input = document.createElement('input');
      input.type = 'hidden';
      input.name = 'manifest';
      input.value = m.manifest_json;
      form.appendChild(input);
      document.body.appendChild(form);
      form.submit();
    } catch (e: unknown) {
      toast(errMsg(e), 'err');
      setBusy(false);
    }
  };

  const connectToken = async () => {
    if (!token.trim()) {
      toast('Paste a GitHub personal access token', 'err');
      return;
    }
    setBusy(true);
    try {
      const s = await githubApi.connectPat(token.trim());
      await onConnected(s);
    } catch (e: unknown) {
      toast(errMsg(e), 'err');
    } finally {
      setBusy(false);
    }
  };

  const startDeviceFlow = async () => {
    if (!clientId.trim()) {
      toast('Enter your GitHub OAuth App Client ID (Device Flow enabled)', 'err');
      return;
    }
    setBusy(true);
    stopPolling();
    try {
      const started = await githubApi.deviceStart(clientId.trim());
      setDevice(started);
      const intervalMs = Math.max(5, started.interval || 5) * 1000;
      const cid = clientId.trim();
      pollRef.current = window.setInterval(async () => {
        try {
          const res = await githubApi.devicePoll(cid, started.device_code);
          if (res.connected && res.status) {
            await onConnected(res.status);
          }
        } catch {
          /* keep polling until expiry */
        }
      }, intervalMs);
    } catch (e: unknown) {
      toast(errMsg(e), 'err');
    } finally {
      setBusy(false);
    }
  };

  const disconnect = async () => {
    stopPolling();
    setBusy(true);
    try {
      await githubApi.disconnect();
      const empty: GitHubStatus = {
        connected: false,
        username: null,
        avatar_url: null,
        auth_kind: null,
        connected_epoch: null,
        has_token: false,
      };
      setStatus(empty);
      setRepos([]);
      setShowRepos(false);
      setDevice(null);
      onStatusChange?.(empty);
      toast('Disconnected GitHub');
    } catch (e: unknown) {
      toast(errMsg(e), 'err');
    } finally {
      setBusy(false);
    }
  };

  const filtered = search.trim()
    ? repos.filter((r) => r.full_name.toLowerCase().includes(search.trim().toLowerCase()))
    : repos;

  return (
    <Panel
      title="GitHub Connection"
      subtitle={
        status?.connected
          ? `Connected as @${status.username} (${status.auth_kind || 'pat'}) — private clones & auto-webhooks enabled.`
          : 'Zero copy-paste: create a private GitHub App in 1 click (Coolify-style), or use Device Login / Token.'
      }
      className="mb-4"
      actions={
        status?.connected ? (
          <div className="flex items-center gap-2">
            <Badge tone="ok">
              <Check className="mr-1 inline h-3 w-3" />@{status.username}
            </Badge>
            <Button size="sm" onClick={() => setShowRepos((v) => !v)}>
              <GitBranch className="h-3.5 w-3.5" /> {showRepos ? 'Hide Repos' : `Repos (${repos.length})`}
            </Button>
            {status.auth_kind === 'github-app' && (
              <Button
                size="sm"
                onClick={async () => {
                  try {
                    await githubApi.refreshAppToken();
                    toast('Refreshed GitHub App token');
                    load();
                  } catch (e: unknown) {
                    toast(errMsg(e), 'err');
                  }
                }}
              >
                <RefreshCw className="h-3.5 w-3.5" />
              </Button>
            )}
            <Button size="sm" variant="danger" onClick={disconnect} disabled={busy}>
              <Unlink className="h-3.5 w-3.5" /> Disconnect
            </Button>
          </div>
        ) : (
          <div className="flex items-center gap-1.5">
            <Button size="sm" variant={mode === 'app' ? 'primary' : 'secondary'} onClick={() => setMode('app')}>
              <Sparkles className="h-3.5 w-3.5" /> 1-Click App
            </Button>
            <Button size="sm" variant={mode === 'device' ? 'primary' : 'secondary'} onClick={() => setMode('device')}>
              Device Login
            </Button>
            <Button size="sm" variant={mode === 'token' ? 'primary' : 'secondary'} onClick={() => setMode('token')}>
              <KeyRound className="h-3.5 w-3.5" /> Token
            </Button>
          </div>
        )
      }
    >
      {!status?.connected ? (
        mode === 'app' ? (
          <div className="flex flex-wrap items-center justify-between gap-3">
            <div className="min-w-0 flex-1 text-[12.5px] text-[#4d4d4d]">
              {appStatus?.configured && !appStatus.installation_id ? (
                <span>
                  GitHub App <strong>{appStatus.slug}</strong> is created — click Install to pick which repos Carbon can access.
                </span>
              ) : (
                <span>
                  Click once → GitHub creates a private App just for this server → pick repos → done. Zero tokens copied.
                </span>
              )}
            </div>
            <div className="flex items-center gap-2">
              {appStatus?.configured && appStatus.install_url ? (
                <a
                  href={appStatus.install_url}
                  className="inline-flex items-center gap-1.5 rounded-[6px] bg-[#171717] px-3.5 py-2 text-[12.5px] font-medium text-white hover:bg-[#333]"
                >
                  Install {appStatus.slug} on GitHub <ExternalLink className="h-3.5 w-3.5" />
                </a>
              ) : (
                <Button variant="primary" onClick={launchOneClickApp} disabled={busy}>
                  <Sparkles className="h-3.5 w-3.5" /> {busy ? 'Redirecting…' : 'Connect with GitHub (1-Click)'}
                </Button>
              )}
            </div>
          </div>
        ) : mode === 'device' ? (
          <div className="space-y-3">
            {!device ? (
              <div className="flex flex-wrap items-center gap-2">
                <input
                  value={clientId}
                  onChange={(e) => setClientId(e.target.value)}
                  placeholder="GitHub OAuth App Client ID (no secret needed)"
                  className="min-w-[260px] flex-1 rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12.5px] outline-none focus:border-[#171717]"
                />
                <Button size="sm" variant="primary" onClick={startDeviceFlow} disabled={busy}>
                  <Link2 className="h-3.5 w-3.5" /> {busy ? 'Starting…' : 'Sign in with GitHub'}
                </Button>
              </div>
            ) : (
              <div className="flex flex-wrap items-center justify-between gap-3 rounded-[8px] border border-[#a7f3d0] bg-[#ecfdf5] px-4 py-3">
                <div>
                  <div className="text-[12px] text-[#065f46]">Enter this code on GitHub to finish connecting:</div>
                  <div className="mt-1 font-mono text-[22px] font-bold tracking-widest text-[#065f46]">
                    {device.user_code}
                  </div>
                </div>
                <div className="flex items-center gap-2">
                  <a
                    href={device.verification_uri}
                    target="_blank"
                    rel="noreferrer"
                    className="inline-flex items-center gap-1.5 rounded-[6px] bg-[#171717] px-3 py-1.5 text-[12.5px] font-medium text-white hover:bg-[#333]"
                  >
                    Open GitHub <ExternalLink className="h-3.5 w-3.5" />
                  </a>
                  <Button size="sm" onClick={() => { stopPolling(); setDevice(null); }}>
                    Cancel
                  </Button>
                </div>
              </div>
            )}
          </div>
        ) : (
          <div className="space-y-2.5">
            <div className="flex flex-wrap items-center gap-2">
              <input
                type="password"
                value={token}
                onChange={(e) => setToken(e.target.value)}
                placeholder="ghp_... or github_pat_..."
                className="min-w-[260px] flex-1 rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12.5px] outline-none focus:border-[#171717]"
              />
              <Button size="sm" variant="primary" onClick={connectToken} disabled={busy}>
                <Link2 className="h-3.5 w-3.5" /> {busy ? 'Connecting…' : 'Connect GitHub'}
              </Button>
            </div>
            <div className="flex flex-wrap items-center gap-2 text-[11.5px] text-[#8f8f8f]">
              <a
                href={PREFILLED_PAT_URL}
                target="_blank"
                rel="noreferrer"
                className="inline-flex items-center gap-1 font-medium text-[#0070f3] hover:underline"
              >
                Create pre-filled GitHub token (1 click) <ExternalLink className="h-3 w-3" />
              </a>
              <span>— scopes already ticked (`repo`, `admin:repo_hook`, `read:org`).</span>
            </div>
          </div>
        )
      ) : showRepos ? (
        <div className="space-y-2.5">
          <input
            value={search}
            onChange={(e) => setSearch(e.target.value)}
            placeholder="Filter repositories…"
            className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-1.5 text-[12.5px] outline-none focus:border-[#171717]"
          />
          {filtered.length === 0 ? (
            <p className="text-[12.5px] text-[#8f8f8f]">No matching repositories found.</p>
          ) : (
            <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
              {filtered.slice(0, 12).map((r) => (
                <div
                  key={r.full_name}
                  className="flex items-center justify-between gap-2 rounded-[8px] border border-[#ebebeb] bg-[#fafafa] px-3 py-2"
                >
                  <div className="min-w-0">
                    <div className="flex items-center gap-1.5">
                      {r.private && <Lock className="h-3 w-3 shrink-0 text-[#8f8f8f]" />}
                      <span className="truncate font-mono text-[12px] font-medium text-[#171717]">
                        {r.full_name}
                      </span>
                    </div>
                    <div className="truncate text-[11px] text-[#8f8f8f]">
                      {r.default_branch}
                      {r.language ? ` · ${r.language}` : ''}
                    </div>
                  </div>
                  {onPickRepo && (
                    <Button size="sm" onClick={() => onPickRepo(r)}>
                      Deploy
                    </Button>
                  )}
                </div>
              ))}
            </div>
          )}
        </div>
      ) : (
        <p className="text-[12.5px] text-[#666]">
          AI agents can now inspect repos, auto-clone private projects, and register HMAC push webhooks with zero manual keys.
        </p>
      )}
    </Panel>
  );
}
