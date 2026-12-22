import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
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
  Menu,
  Package,
  ScrollText,
  Search,
  Server,
  Settings,
  ShieldCheck,
  Store,
  TerminalSquare,
  Wifi,
  X,
} from 'lucide-react';
import { api, setAuthExpiredHandler, type PageId, type TelemetrySnapshot, type ToastItem } from './lib/api';
import { StatusDot, ToastStack } from './components/UI';
import { OverviewPage, type HistoryPoint } from './pages/Overview';
import { SitesPage } from './pages/Sites';
import { AppStorePage } from './pages/AppStore';
import { ContainersPage } from './pages/Containers';
import { DatabasesPage } from './pages/Databases';
import { AgentsPage } from './pages/Agents';
import { FirewallPage, PackagesPage, ProcessesPage, ServicesPage, SystemLogsPage } from './pages/SystemPages';
import {
  ActivityPage,
  BackupsPage,
  CronPage,
  DeploysPage,
  FilesPage,
  HardwarePage,
  SettingsPage,
  TerminalPage,
  TunnelsPage,
} from './pages/ToolsPages';

const NAV_GROUPS: { label: string; items: { id: PageId; label: string; icon: React.ComponentType<any> }[] }[] = [
  {
    label: 'Core',
    items: [
      { id: 'overview', label: 'Overview', icon: LayoutDashboard },
      { id: 'sites', label: 'Websites', icon: LayoutTemplate },
      { id: 'apps', label: 'App Store', icon: Store },
      { id: 'containers', label: 'Containers', icon: Box },
      { id: 'databases', label: 'Databases', icon: Database },
    ],
  },
  {
    label: 'Deploy & Edge',
    items: [
      { id: 'deploys', label: 'Deployments', icon: GitBranch },
      { id: 'tunnels', label: 'Domains & Tunnels', icon: Globe },
    ],
  },
  {
    label: 'System',
    items: [
      { id: 'processes', label: 'Processes', icon: Cpu },
      { id: 'logs', label: 'System Logs', icon: ScrollText },
      { id: 'firewall', label: 'Firewall & Ports', icon: ShieldCheck },
      { id: 'services', label: 'Services', icon: Server },
      { id: 'packages', label: 'Packages & Power', icon: Package },
    ],
  },
  {
    label: 'Storage & Tools',
    items: [
      { id: 'files', label: 'Files', icon: FolderOpen },
      { id: 'backups', label: 'Backups', icon: Archive },
      { id: 'terminal', label: 'Terminal', icon: TerminalSquare },
      { id: 'cron', label: 'Cron Jobs', icon: Clock },
    ],
  },
  {
    label: 'Admin',
    items: [
      { id: 'hardware', label: 'Hardware & Wi-Fi', icon: Wifi },
      { id: 'agents', label: 'AI Agents', icon: Bot },
      { id: 'activity', label: 'Activity', icon: Activity },
      { id: 'settings', label: 'Settings', icon: Settings },
    ],
  },
];

const ALL_NAV = NAV_GROUPS.flatMap((g) => g.items.map((i) => ({ ...i, group: g.label })));

export function App() {
  const [authReady, setAuthReady] = useState(false);
  const [user, setUser] = useState<string | null>(null);
  const [loginUser, setLoginUser] = useState('');
  const [loginPass, setLoginPass] = useState('');
  const [loginTotp, setLoginTotp] = useState('');
  const [needTotp, setNeedTotp] = useState(false);
  const [loginErr, setLoginErr] = useState('');
  const [loginBusy, setLoginBusy] = useState(false);

  const [page, setPage] = useState<PageId>('overview');
  const [sidebarOpen, setSidebarOpen] = useState(false);
  const [cmdOpen, setCmdOpen] = useState(false);
  const [cmdQuery, setCmdQuery] = useState('');
  const [toasts, setToasts] = useState<ToastItem[]>([]);

  const [telemetry, setTelemetry] = useState<TelemetrySnapshot | null>(null);
  const [history, setHistory] = useState<HistoryPoint[]>([]);
  const lastNet = useRef<{ t: number; rx: number; tx: number } | null>(null);

  const toast = useCallback((message: string, kind: 'ok' | 'err' = 'ok') => {
    const id = Date.now() + Math.random();
    setToasts((p) => [...p, { id, message, kind }]);
    setTimeout(() => setToasts((p) => p.filter((x) => x.id !== id)), 3500);
  }, []);

  useEffect(() => {
    setAuthExpiredHandler(() => setUser(null));
    api<{ username?: string }>('/api/auth/me')
      .then((d) => setUser(d?.username || null))
      .catch(() => setUser(null))
      .finally(() => setAuthReady(true));
  }, []);

  useEffect(() => {
    if (!user) return;
    const onSnap = (snap: TelemetrySnapshot) => {
      setTelemetry(snap);
      const now = Date.now();
      let rx = 0;
      let tx = 0;
      if (lastNet.current) {
        const dt = Math.max((now - lastNet.current.t) / 1000, 0.5);
        rx = Math.max(0, (snap.net_rx_bytes - lastNet.current.rx) / dt);
        tx = Math.max(0, (snap.net_tx_bytes - lastNet.current.tx) / dt);
      }
      lastNet.current = { t: now, rx: snap.net_rx_bytes, tx: snap.net_tx_bytes };
      const memPct = snap.memory.total_kb ? (snap.memory.used_kb / snap.memory.total_kb) * 100 : 0;
      const time = new Date(now).toLocaleTimeString([], { hour12: false, minute: '2-digit', second: '2-digit' });
      setHistory((prev) => [...prev.slice(-149), { time, cpu: snap.cpu_percent, mem: memPct, rx, tx }]);
    };

    const es = new EventSource('/api/telemetry/stream', { withCredentials: true });
    es.onmessage = (ev) => {
      try { onSnap(JSON.parse(ev.data)); } catch {}
    };
    return () => es.close();
  }, [user]);

  useEffect(() => {
    const h = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'k') {
        e.preventDefault();
        setCmdQuery('');
        setCmdOpen((v) => !v);
      }
      if (e.key === 'Escape') setCmdOpen(false);
    };
    window.addEventListener('keydown', h);
    return () => window.removeEventListener('keydown', h);
  }, []);

  const cmdMatches = useMemo(() => {
    const q = cmdQuery.toLowerCase();
    return ALL_NAV.filter((i) => !q || i.label.toLowerCase().includes(q) || i.group.toLowerCase().includes(q));
  }, [cmdQuery]);

  const jump = (p: PageId) => {
    setPage(p);
    setSidebarOpen(false);
    setCmdOpen(false);
  };

  const handleLogin = async (e: React.FormEvent) => {
    e.preventDefault();
    setLoginErr('');
    setLoginBusy(true);
    try {
      const res = await api<{ username?: string }>('/api/auth/login', {
        method: 'POST',
        body: { username: loginUser.trim(), password: loginPass, ...(needTotp ? { totp_code: loginTotp.trim() } : {}) } as any,
      });
      setUser(res.username || loginUser.trim());
    } catch (err: any) {
      if (err.data?.totp_required) {
        setNeedTotp(true);
        setLoginErr('Two-factor enabled: enter the 6-digit authenticator code (or a recovery code).');
      } else {
        setLoginErr(err.message || 'Invalid credentials');
      }
    } finally {
      setLoginBusy(false);
    }
  };

  if (!authReady) {
    return <div className="flex h-screen items-center justify-center bg-[#fafafa] text-[13px] text-[#8f8f8f]">Loading Carbon Panel…</div>;
  }

  if (!user) {
    return (
      <div className="flex min-h-screen items-center justify-center bg-[#fafafa] p-6">
        <div className="grid w-full max-w-[900px] grid-cols-1 overflow-hidden rounded-[16px] border border-[#ebebeb] bg-white shadow-[0_8px_28px_rgba(0,0,0,0.08)] md:grid-cols-2">
          <div className="relative flex min-h-[260px] flex-col justify-between overflow-hidden border-b border-[#ebebeb] bg-[#fafafa] p-9 md:border-r md:border-b-0">
            <div className="login-mesh pointer-events-none absolute -inset-16" />
            <div className="relative z-10">
              <div className="mb-3 font-mono text-[11px] font-medium uppercase tracking-[0.06em] text-[#666]">Carbon · Control Plane</div>
              <h2 className="text-[30px] font-semibold leading-[1.15] tracking-[-1.2px] text-[#171717]">
                Every service, container, and log in one place.
              </h2>
              <p className="mt-3 text-[13.5px] leading-relaxed text-[#4d4d4d]">
                App Store, Docker Engine, Processes, Journald, Firewall, Backups, Files, Shell, and Cloudflare Tunnels.
              </p>
            </div>
            <div className="relative z-10 flex items-center gap-3 border-t border-black/10 pt-4">
              <img src="/logo.jpg" alt="Carbon Panel" className="h-7 w-7 rounded-[6px] border border-[#ebebeb]" />
              <div>
                <div className="text-[13.5px] font-semibold text-[#171717]">Carbon Panel</div>
                <div className="text-[11.5px] text-[#666]">Self-hosted Linux management</div>
              </div>
            </div>
          </div>

          <div className="flex items-center justify-center p-9">
            <form onSubmit={handleLogin} className="w-full max-w-[300px]">
              <div className="mb-2 font-mono text-[11px] font-medium uppercase tracking-[0.06em] text-[#8f8f8f]">Sign In</div>
              <h1 className="text-[24px] font-semibold tracking-[-0.6px] text-[#171717]">Welcome back</h1>
              <p className="mb-6 mt-1 text-[13px] text-[#8f8f8f]">Authenticate to manage this host.</p>
              {loginErr && (
                <div className="mb-4 rounded-[6px] border border-[#fbd5d5] bg-[#fff5f5] px-3 py-2 text-[12.5px] text-[#c50000]">
                  {loginErr}
                </div>
              )}
              <label className="mb-3.5 block">
                <span className="mb-1.5 block text-[12px] font-medium text-[#4d4d4d]">Username</span>
                <input
                  value={loginUser}
                  onChange={(e) => setLoginUser(e.target.value)}
                  required
                  autoComplete="username"
                  placeholder="Enter username"
                  className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 text-[13.5px] outline-none focus:border-[#171717]"
                />
              </label>
              <label className="mb-5 block">
                <span className="mb-1.5 block text-[12px] font-medium text-[#4d4d4d]">Password</span>
                <input
                  type="password"
                  value={loginPass}
                  onChange={(e) => setLoginPass(e.target.value)}
                  required
                  autoComplete="current-password"
                  placeholder="Enter password"
                  className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 text-[13.5px] outline-none focus:border-[#171717]"
                />
              </label>
              {needTotp && (
                <label className="mb-5 block">
                  <span className="mb-1.5 block text-[12px] font-medium text-[#4d4d4d]">Authenticator code</span>
                  <input
                    value={loginTotp}
                    onChange={(e) => setLoginTotp(e.target.value)}
                    autoComplete="one-time-code"
                    inputMode="text"
                    placeholder="123456 or recovery code"
                    className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[13.5px] outline-none focus:border-[#171717]"
                  />
                </label>
              )}
              <button
                type="submit"
                disabled={loginBusy}
                className="h-10 w-full rounded-full bg-[#171717] text-[13.5px] font-medium text-white transition-colors hover:bg-[#2b2b2b] disabled:opacity-50"
              >
                {loginBusy ? 'Signing in…' : 'Sign in'}
              </button>
              <div className="mt-6 border-t border-[#ebebeb] pt-3 font-mono text-[11px] text-[#8f8f8f]">
                Carbon Panel · Private Server Control
              </div>
            </form>
          </div>
        </div>
      </div>
    );
  }

  const currentMeta = ALL_NAV.find((i) => i.id === page);

  return (
    <div className="flex min-h-screen bg-[#fafafa] text-[#171717]">
      {/* Sidebar */}
      <aside
        className={`fixed inset-y-0 left-0 z-40 flex w-[236px] shrink-0 flex-col border-r border-[#ebebeb] bg-white transition-transform md:sticky md:top-0 md:h-screen md:translate-x-0 ${
          sidebarOpen ? 'translate-x-0 shadow-xl' : '-translate-x-full'
        }`}
      >
        <div className="flex h-14 items-center justify-between border-b border-[#ebebeb] px-4">
          <div className="flex items-center gap-2.5">
            <img src="/logo.jpg" alt="Carbon" className="h-7 w-7 rounded-[6px] border border-[#ebebeb]" />
            <div>
              <div className="text-[13.5px] font-semibold leading-none tracking-[-0.02em]">Carbon</div>
              <div className="mt-0.5 font-mono text-[10.5px] text-[#8f8f8f]">Server Panel</div>
            </div>
          </div>
          <button onClick={() => setSidebarOpen(false)} className="rounded p-1 text-[#8f8f8f] md:hidden">
            <X className="h-4 w-4" />
          </button>
        </div>

        <nav className="flex-1 overflow-y-auto px-2.5 py-3">
          {NAV_GROUPS.map((g, gi) => (
            <div key={g.label} className={gi > 0 ? 'mt-4' : ''}>
              <div className="mb-1 px-2.5 font-mono text-[10px] font-medium uppercase tracking-[0.06em] text-[#a1a1a1]">
                {g.label}
              </div>
              <div className="space-y-0.5">
                {g.items.map((item) => {
                  const Icon = item.icon;
                  const active = page === item.id;
                  return (
                    <button
                      key={item.id}
                      onClick={() => jump(item.id)}
                      className={`flex w-full items-center gap-2.5 rounded-[6px] px-2.5 py-1.5 text-[13px] font-medium transition-colors ${
                        active ? 'bg-[#f2f2f2] text-[#171717]' : 'text-[#555] hover:bg-[#f7f7f7] hover:text-[#171717]'
                      }`}
                    >
                      <Icon className={`h-4 w-4 shrink-0 ${active ? 'text-[#0070f3]' : 'text-[#8f8f8f]'}`} />
                      <span className="truncate">{item.label}</span>
                    </button>
                  );
                })}
              </div>
            </div>
          ))}
        </nav>

        <div className="border-t border-[#ebebeb] bg-[#fafafa] px-3.5 py-3">
          <div className="mb-1.5 flex items-center gap-2 font-mono text-[11.5px] font-medium text-[#171717]">
            <StatusDot active={!!telemetry} />
            <span className="truncate">{telemetry?.hostname || 'Connecting…'}</span>
          </div>
          <div className="flex items-center justify-between text-[11.5px] text-[#8f8f8f]">
            <span className="truncate font-mono">{user}</span>
            <button
              onClick={async () => {
                await api('/api/auth/logout', { method: 'POST' }).catch(() => {});
                setUser(null);
              }}
              className="font-medium text-[#0070f3] hover:underline"
            >
              Sign out
            </button>
          </div>
        </div>
      </aside>

      {/* Main */}
      <div className="flex min-w-0 flex-1 flex-col">
        <header className="sticky top-0 z-20 flex h-14 items-center justify-between border-b border-[#ebebeb] bg-[#fafafa]/90 px-4 backdrop-blur-md md:px-6">
          <div className="flex items-center gap-2.5">
            <button onClick={() => setSidebarOpen(true)} className="rounded-[6px] p-1.5 text-[#555] hover:bg-[#f2f2f2] md:hidden">
              <Menu className="h-4 w-4" />
            </button>
            <div className="flex items-center gap-2 text-[13px]">
              <span className="text-[#8f8f8f]">{currentMeta?.group}</span>
              <span className="text-[#d4d4d4]">/</span>
              <span className="font-semibold text-[#171717]">{currentMeta?.label}</span>
            </div>
          </div>
          <button
            onClick={() => { setCmdQuery(''); setCmdOpen(true); }}
            className="inline-flex h-8 items-center gap-3 rounded-[6px] border border-[#ebebeb] bg-white px-2.5 text-[12px] text-[#8f8f8f] shadow-[0_1px_1px_rgba(0,0,0,0.03)] hover:border-[#d4d4d4] hover:text-[#171717]"
          >
            <span className="inline-flex items-center gap-1.5"><Search className="h-3.5 w-3.5" /> Jump to…</span>
            <kbd className="rounded border border-[#ebebeb] bg-[#fafafa] px-1.5 py-0.5 font-mono text-[10px] text-[#666]">Ctrl K</kbd>
          </button>
        </header>

        <main className="mx-auto w-full max-w-[1360px] flex-1 px-4 py-5 pb-20 md:px-6 md:pb-8">
          {page === 'overview' && <OverviewPage telemetry={telemetry} history={history} onJump={jump} />}
          {page === 'apps' && <AppStorePage toast={toast} onJump={jump} />}
          {page === 'containers' && <ContainersPage toast={toast} onJump={jump} />}
          {page === 'databases' && <DatabasesPage toast={toast} onJump={jump} />}
          {page === 'deploys' && <DeploysPage toast={toast} />}
          {page === 'tunnels' && <TunnelsPage toast={toast} />}
          {page === 'processes' && <ProcessesPage toast={toast} />}
          {page === 'logs' && <SystemLogsPage toast={toast} />}
          {page === 'firewall' && <FirewallPage />}
          {page === 'services' && <ServicesPage toast={toast} />}
          {page === 'packages' && <PackagesPage toast={toast} />}
          {page === 'files' && <FilesPage toast={toast} />}
          {page === 'backups' && <BackupsPage toast={toast} />}
          {page === 'terminal' && <TerminalPage />}
          {page === 'cron' && <CronPage toast={toast} />}
          {page === 'hardware' && <HardwarePage />}
          {page === 'agents' && <AgentsPage toast={toast} />}
          {page === 'activity' && <ActivityPage />}
          {page === 'settings' && <SettingsPage toast={toast} />}
          {page === 'sites' && <SitesPage toast={toast} />}
        </main>
      </div>

      {/* Mobile Bottom Nav */}
      <nav className="fixed inset-x-0 bottom-0 z-30 grid h-14 grid-cols-5 border-t border-[#ebebeb] bg-white md:hidden">
        {([
          ['overview', 'Home', LayoutDashboard],
          ['apps', 'Apps', Store],
          ['containers', 'Docker', Box],
          ['files', 'Files', FolderOpen],
          ['terminal', 'Shell', TerminalSquare],
        ] as [PageId, string, React.ComponentType<any>][]).map(([id, label, Icon]) => (
          <button
            key={id}
            onClick={() => jump(id)}
            className={`flex flex-col items-center justify-center gap-0.5 text-[10px] font-medium ${
              page === id ? 'text-[#0070f3]' : 'text-[#8f8f8f]'
            }`}
          >
            <Icon className="h-4 w-4" />
            <span>{label}</span>
          </button>
        ))}
      </nav>

      {/* Ctrl+K Command Palette */}
      {cmdOpen && (
        <div className="fixed inset-0 z-50 flex items-start justify-center bg-black/30 pt-[14vh] p-4 backdrop-blur-[2px]" onClick={() => setCmdOpen(false)}>
          <div className="w-full max-w-lg overflow-hidden rounded-[12px] border border-[#ebebeb] bg-white shadow-[0_12px_36px_rgba(0,0,0,0.16)]" onClick={(e) => e.stopPropagation()}>
            <div className="flex items-center border-b border-[#ebebeb] px-4">
              <Search className="h-4 w-4 text-[#8f8f8f]" />
              <input
                autoFocus
                value={cmdQuery}
                onChange={(e) => setCmdQuery(e.target.value)}
                placeholder="Jump to any page…"
                className="h-12 flex-1 px-3 text-[14px] outline-none"
              />
            </div>
            <div className="max-h-72 overflow-y-auto p-1.5">
              {cmdMatches.map((m) => {
                const Icon = m.icon;
                return (
                  <button
                    key={m.id}
                    onClick={() => jump(m.id)}
                    className="flex w-full items-center justify-between rounded-[6px] px-3 py-2 text-[13px] text-[#171717] hover:bg-[#f2f2f2]"
                  >
                    <span className="flex items-center gap-2.5"><Icon className="h-4 w-4 text-[#666]" />{m.label}</span>
                    <span className="font-mono text-[11px] text-[#8f8f8f]">{m.group}</span>
                  </button>
                );
              })}
            </div>
          </div>
        </div>
      )}

      <ToastStack items={toasts} />
    </div>
  );
}
