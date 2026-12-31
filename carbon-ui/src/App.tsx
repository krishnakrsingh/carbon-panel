import React, { useCallback, useEffect, useMemo, useState } from 'react';
import {
  Bell,
  Box,
  ChevronDown,
  ExternalLink,
  FolderOpen,
  Keyboard,
  LayoutDashboard,
  Menu,
  Moon,
  Search,
  Server,
  Store,
  Sun,
  TerminalSquare,
  X,
} from 'lucide-react';
import { api, setAuthExpiredHandler, type PageId, type ToastItem } from './lib/api';
import { StatusDot, ToastStack } from './components/UI';
import { LoginScreen, SetupScreen, type SetupCompletion } from './features/auth';
import { ErrorBoundary } from './app/ErrorBoundary';
import { NAV_GROUPS, type NavItem } from './app/nav';
import { navigateToPage, readCurrentPage } from './app/router';
import { useTelemetryStream } from './app/useTelemetryStream';
import { useApprovalNotifications } from './features/agents/useApprovalNotifications';

interface NotificationItem {
  id: string;
  title: string;
  detail: string;
  read?: boolean;
}

interface RemoteHost {
  id: string;
  name: string;
  url: string;
}

interface VersionInfo {
  current?: string;
  latest?: string;
  update_available?: boolean;
  notes?: string;
  release_url?: string;
}

// Route-level code splitting: each page is its own chunk so the initial
// bundle stays small on slow links / low-power boards.
const OverviewPage = React.lazy(() => import('./pages/OverviewPage').then((m) => ({ default: m.OverviewPage })));
const SitesPage = React.lazy(() => import('./pages/SitesPage').then((m) => ({ default: m.SitesPage })));
const AppStorePage = React.lazy(() => import('./pages/AppStorePage').then((m) => ({ default: m.AppStorePage })));
const ContainersPage = React.lazy(() => import('./pages/ContainersPage').then((m) => ({ default: m.ContainersPage })));
const DatabasesPage = React.lazy(() => import('./pages/DatabasesPage').then((m) => ({ default: m.DatabasesPage })));
const AgentsPage = React.lazy(() => import('./pages/AgentsPage').then((m) => ({ default: m.AgentsPage })));
const FirewallPage = React.lazy(() => import('./pages/FirewallPage').then((m) => ({ default: m.FirewallPage })));
const PackagesPage = React.lazy(() => import('./pages/PackagesPage').then((m) => ({ default: m.PackagesPage })));
const ProcessesPage = React.lazy(() => import('./pages/ProcessesPage').then((m) => ({ default: m.ProcessesPage })));
const ServicesPage = React.lazy(() => import('./pages/ServicesPage').then((m) => ({ default: m.ServicesPage })));
const SystemLogsPage = React.lazy(() => import('./pages/SystemLogsPage').then((m) => ({ default: m.SystemLogsPage })));
const ActivityPage = React.lazy(() => import('./pages/ActivityPage').then((m) => ({ default: m.ActivityPage })));
const BackupsPage = React.lazy(() => import('./pages/BackupsPage').then((m) => ({ default: m.BackupsPage })));
const CronPage = React.lazy(() => import('./pages/CronPage').then((m) => ({ default: m.CronPage })));
const DeploysPage = React.lazy(() => import('./pages/ProjectsPage').then((m) => ({ default: m.ProjectsPage })));
const FilesPage = React.lazy(() => import('./pages/FilesPage').then((m) => ({ default: m.FilesPage })));
const HardwarePage = React.lazy(() => import('./pages/HardwarePage').then((m) => ({ default: m.HardwarePage })));
const SettingsPage = React.lazy(() => import('./pages/SettingsPage').then((m) => ({ default: m.SettingsPage })));
const TerminalPage = React.lazy(() => import('./pages/TerminalPage').then((m) => ({ default: m.TerminalPage })));
const DomainsPage = React.lazy(() => import('./pages/DomainsPage').then((m) => ({ default: m.DomainsPage })));
const SecurityPage = React.lazy(() => import('./pages/SecurityPage').then((m) => ({ default: m.SecurityPage })));
const MonitorsPage = React.lazy(() => import('./pages/MonitorsPage').then((m) => ({ default: m.MonitorsPage })));

export function App() {
  const [authReady, setAuthReady] = useState(false);
  const [user, setUser] = useState<string | null>(null);
  const [loginUser, setLoginUser] = useState('');
  const [loginPass, setLoginPass] = useState('');
  const [loginTotp, setLoginTotp] = useState('');
  const [needTotp, setNeedTotp] = useState(false);
  const [loginErr, setLoginErr] = useState('');
  const [loginBusy, setLoginBusy] = useState(false);
  const [initialized, setInitialized] = useState(true);
  const [setupUser, setSetupUser] = useState('admin');
  const [setupPass, setSetupPass] = useState('');
  const [setupPass2, setSetupPass2] = useState('');
  const [setupBind, setSetupBind] = useState('127.0.0.1:18080');
  const [setupToken, setSetupToken] = useState('');
  const [setupTokenRequired, setSetupTokenRequired] = useState(true);
  const [setupMode, setSetupMode] = useState<'direct' | 'tunnel'>('direct');
  const [setupCfEnabled, setSetupCfEnabled] = useState(false);
  const [setupErr, setSetupErr] = useState('');
  const [setupBusy, setSetupBusy] = useState(false);
  const [setupComplete, setSetupComplete] = useState<SetupCompletion | null>(null);
  const [profile, setProfile] = useState<{ exposure_mode: 'direct' | 'tunnel'; cloudflare_enabled: boolean }>({
    exposure_mode: 'direct',
    cloudflare_enabled: false,
  });

  const [page, setPage] = useState<PageId>(() => readCurrentPage());
  const [sidebarOpen, setSidebarOpen] = useState(false);
  const [cmdOpen, setCmdOpen] = useState(false);
  const [cmdQuery, setCmdQuery] = useState('');
  const [shortcutsOpen, setShortcutsOpen] = useState(false);
  const [bellOpen, setBellOpen] = useState(false);
  const [notifs, setNotifs] = useState<NotificationItem[]>([]);
  const [remoteHosts, setRemoteHosts] = useState<RemoteHost[]>([]);
  const [hostsOpen, setHostsOpen] = useState(false);
  const [versionInfo, setVersionInfo] = useState<VersionInfo | null>(null);
  const [updateOpen, setUpdateOpen] = useState(false);
  const [searchHits, setSearchHits] = useState<{ kind: string; label: string; detail: string; page: PageId }[]>([]);
  const [darkMode, setDarkMode] = useState<boolean>(() => {
    try {
      return localStorage.getItem('carbon-theme') === 'dark';
    } catch {
      return false;
    }
  });
  const [toasts, setToasts] = useState<ToastItem[]>([]);

  useEffect(() => {
    document.documentElement.classList.toggle('dark', darkMode);
    try {
      localStorage.setItem('carbon-theme', darkMode ? 'dark' : 'light');
    } catch {}
  }, [darkMode]);

  useEffect(() => {
    if (!cmdOpen || !user) {
      setSearchHits([]);
      return;
    }
    const q = cmdQuery.trim();
    if (!q) {
      setSearchHits([]);
      return;
    }
    const t = setTimeout(() => {
      api<{ hits?: { kind: string; label: string; detail: string; page: PageId }[] }>(
        `/api/search?q=${encodeURIComponent(q)}`,
      )
        .then((d) => setSearchHits(Array.isArray(d?.hits) ? d.hits : []))
        .catch(() => setSearchHits([]));
    }, 150);
    return () => clearTimeout(t);
  }, [cmdOpen, cmdQuery, user]);

  const { telemetry, history } = useTelemetryStream(!!user);

  useEffect(() => {
    const onPop = () => setPage(readCurrentPage());
    window.addEventListener('popstate', onPop);
    return () => window.removeEventListener('popstate', onPop);
  }, []);

  const toast = useCallback((message: string, kind: 'ok' | 'err' | 'warn' = 'ok') => {
    const id = Date.now() + Math.random();
    setToasts((p) => {
      if (p.some((x) => x.message === message && x.kind === kind)) {
        return p;
      }
      return [...p.slice(-2), { id, message, kind }];
    });
    setTimeout(() => setToasts((p) => p.filter((x) => x.id !== id)), 3500);
  }, []);

  // Global MCP approval polling + in-app/browser notifications (same
  // /api/mcp/approvals endpoint the Agents page uses).
  const approvalNotifications = useApprovalNotifications({ enabled: !!user, onToast: toast });

  const refreshProfile = useCallback(() => {
    api<{ exposure_mode?: 'direct' | 'tunnel'; cloudflare_enabled?: boolean }>('/api/system/profile')
      .then((p) => setProfile({
        exposure_mode: p.exposure_mode === 'tunnel' ? 'tunnel' : 'direct',
        cloudflare_enabled: !!p.cloudflare_enabled,
      }))
      .catch(() => {});
  }, []);

  useEffect(() => {
    setAuthExpiredHandler(() => setUser(null));
    api<{ username?: string; initialized?: boolean; exposure_mode?: 'direct' | 'tunnel'; cloudflare_enabled?: boolean }>('/api/auth/me')
      .then((d) => {
        const isInit = d?.initialized !== false;
        setInitialized(isInit);
        setUser(d?.username || null);
        if (d?.username) {
          setProfile({
            exposure_mode: d.exposure_mode === 'tunnel' ? 'tunnel' : 'direct',
            cloudflare_enabled: !!d.cloudflare_enabled,
          });
        } else if (!isInit) {
          api<{ setup_token_required?: boolean }>('/api/auth/setup/status')
            .then((s) => setSetupTokenRequired(s?.setup_token_required !== false))
            .catch(() => {});
        }
      })
      .catch(() => setUser(null))
      .finally(() => setAuthReady(true));
  }, []);

  useEffect(() => {
    if (!user) return;
    api<VersionInfo>('/api/system/version').then(setVersionInfo).catch(() => {});
    api<NotificationItem[]>('/api/notifications').then((d) => setNotifs(Array.isArray(d) ? d : [])).catch(() => {});
    api<{ hosts?: RemoteHost[] }>('/api/hosts').then((d) => setRemoteHosts(Array.isArray(d?.hosts) ? d.hosts : [])).catch(() => {});
  }, [user]);

  useEffect(() => {
    const h = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'k') {
        e.preventDefault();
        setCmdQuery('');
        setCmdOpen((v) => !v);
      }
      if (e.key === '?' && !e.ctrlKey && !e.metaKey) {
        const tag = (e.target as HTMLElement | null)?.tagName;
        if (tag !== 'INPUT' && tag !== 'TEXTAREA' && tag !== 'SELECT') {
          e.preventDefault();
          setShortcutsOpen((v) => !v);
        }
      }
      if (e.key === 'Escape') { setCmdOpen(false); setShortcutsOpen(false); setBellOpen(false); setHostsOpen(false); }
    };
    window.addEventListener('keydown', h);
    return () => window.removeEventListener('keydown', h);
  }, []);

  const edgeLabel =
    profile.exposure_mode === 'tunnel'
      ? 'Tunnels & Access'
      : profile.cloudflare_enabled
        ? 'Domains & Tunnels'
        : 'Domains & HTTPS';

  const { primaryGroups, advancedItems } = useMemo(() => {
    const isVisible = (item: NavItem) => item.id !== 'hardware' || !!telemetry?.wireless_iface;
    const relabel = (item: NavItem): NavItem =>
      item.id === 'tunnels' ? { ...item, label: edgeLabel } : item;

    const primary = NAV_GROUPS.filter((g) => !g.advanced)
      .map((g) => ({
        ...g,
        items: g.items.filter((item) => !item.advanced && isVisible(item)).map(relabel),
      }))
      .filter((g) => g.items.length > 0);

    const advanced = NAV_GROUPS.filter((g) => g.advanced)
      .flatMap((g) => g.items)
      .filter(isVisible)
      .map(relabel);

    return { primaryGroups: primary, advancedItems: advanced };
  }, [edgeLabel, telemetry?.wireless_iface]);

  const [advancedOpen, setAdvancedOpen] = useState<boolean>(() =>
    NAV_GROUPS.some((g) => g.advanced && g.items.some((i) => i.id === readCurrentPage())),
  );
  useEffect(() => {
    if (advancedItems.some((i) => i.id === page)) setAdvancedOpen(true);
  }, [page, advancedItems]);

  const allNav = useMemo(
    () => [
      ...primaryGroups.flatMap((g) => g.items.map((i) => ({ ...i, group: g.label }))),
      ...advancedItems.map((i) => ({ ...i, group: 'Advanced' })),
    ],
    [primaryGroups, advancedItems],
  );

  const cmdMatches = useMemo(() => {
    const q = cmdQuery.toLowerCase();
    return allNav.filter((i) => !q || i.label.toLowerCase().includes(q) || i.group.toLowerCase().includes(q));
  }, [cmdQuery, allNav]);

  const jump = (p: PageId) => {
    setPage(p);
    navigateToPage(p);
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
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ username: loginUser.trim(), password: loginPass, ...(needTotp ? { totp_code: loginTotp.trim() } : {}) }),
      });
      setUser(res.username || loginUser.trim());
      refreshProfile();
    } catch (err: unknown) {
      const e = err as { data?: { totp_required?: boolean }; message?: string };
      if (e.data?.totp_required) {
        setNeedTotp(true);
        setLoginErr('Two-factor enabled: enter the 6-digit authenticator code (or a recovery code).');
      } else {
        setLoginErr(e.message || 'Invalid credentials');
      }
    } finally {
      setLoginBusy(false);
    }
  };

  if (!authReady) {
    return <div className="flex h-screen items-center justify-center bg-[#fafafa] text-[13px] text-[#8f8f8f]">Loading Carbon Panel…</div>;
  }

  const handleSetup = async (e: React.FormEvent) => {
    e.preventDefault();
    setSetupErr('');
    if (setupPass !== setupPass2) {
      setSetupErr('Passwords do not match.');
      return;
    }
    setSetupBusy(true);
    try {
      const res = await api<{ username?: string; restart_required?: boolean }>('/api/auth/setup', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({
          username: setupUser.trim(),
          password: setupPass,
          bind: setupBind,
          exposure_mode: setupMode,
          cloudflare_enabled: setupMode === 'tunnel' ? true : setupCfEnabled,
          ...(setupToken.trim() ? { setup_token: setupToken.trim() } : {}),
        }),
      });
      setProfile({
        exposure_mode: setupMode,
        cloudflare_enabled: setupMode === 'tunnel' ? true : setupCfEnabled,
      });
      setSetupComplete({
        username: res.username || setupUser.trim(),
        restartRequired: res.restart_required !== false,
      });
    } catch (err: unknown) {
      const e = err as { message?: string };
      setSetupErr(e.message || 'Setup failed');
    } finally {
      setSetupBusy(false);
    }
  };

  if (!initialized || setupComplete) {
    return (
      <SetupScreen
        darkMode={darkMode}
        onToggleDark={() => setDarkMode((v) => !v)}
        setupUser={setupUser}
        setSetupUser={setSetupUser}
        setupPass={setupPass}
        setSetupPass={setSetupPass}
        setupPass2={setupPass2}
        setSetupPass2={setSetupPass2}
        setupBind={setupBind}
        setSetupBind={setSetupBind}
        setupToken={setupToken}
        setSetupToken={setSetupToken}
        setupTokenRequired={setupTokenRequired}
        setupMode={setupMode}
        setSetupMode={setSetupMode}
        setupCfEnabled={setupCfEnabled}
        setSetupCfEnabled={setSetupCfEnabled}
        setupErr={setupErr}
        setSetupErr={setSetupErr}
        setupBusy={setupBusy}
        setupComplete={setupComplete}
        onSubmit={handleSetup}
        onEnterDashboard={() => {
          const uname = setupComplete?.username || setupUser.trim();
          setSetupComplete(null);
          setInitialized(true);
          setUser(uname);
        }}
      />
    );
  }

  if (!user) {
    return (
      <LoginScreen
        darkMode={darkMode}
        onToggleDark={() => setDarkMode((v) => !v)}
        loginUser={loginUser}
        setLoginUser={setLoginUser}
        loginPass={loginPass}
        setLoginPass={setLoginPass}
        loginTotp={loginTotp}
        setLoginTotp={setLoginTotp}
        needTotp={needTotp}
        loginErr={loginErr}
        loginBusy={loginBusy}
        onSubmit={handleLogin}
      />
    );
  }

  const currentMeta = allNav.find((i) => i.id === page);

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
          {primaryGroups.map((g, gi) => (
            <div key={g.label} className={gi > 0 ? 'mt-4' : ''}>
              <div className="mb-1 px-2.5 font-mono text-[10px] font-medium uppercase tracking-[0.06em] text-[#a1a1a1]">
                {g.label}
              </div>
              <div className="space-y-0.5">
                {g.items.map((item) => {
                  const Icon = item.icon;
                  const active = page === item.id;
                  const showApprovalBadge = item.id === 'agents' && approvalNotifications.pendingCount > 0;
                  return (
                    <button
                      key={item.id}
                      onClick={() => jump(item.id)}
                      title={item.reason}
                      className={`flex w-full items-center gap-2.5 rounded-[6px] px-2.5 py-1.5 text-[13px] font-medium transition-colors ${
                        active ? 'bg-[#f2f2f2] text-[#171717]' : 'text-[#555] hover:bg-[#f7f7f7] hover:text-[#171717]'
                      }`}
                    >
                      <Icon className={`h-4 w-4 shrink-0 ${active ? 'text-[#0070f3]' : 'text-[#8f8f8f]'}`} />
                      <span className="min-w-0 truncate">{item.label}</span>
                      {showApprovalBadge && (
                        <span
                          className="ml-auto inline-flex h-4 min-w-[16px] shrink-0 items-center justify-center rounded-full bg-[#c50000] px-1 font-mono text-[9.5px] font-semibold leading-none text-white"
                          title={`${approvalNotifications.pendingCount} pending approval${approvalNotifications.pendingCount === 1 ? '' : 's'}`}
                        >
                          {approvalNotifications.pendingCount > 99 ? '99+' : approvalNotifications.pendingCount}
                        </span>
                      )}
                    </button>
                  );
                })}
              </div>
            </div>
          ))}

          {advancedItems.length > 0 && (
            <div className="mt-4 border-t border-[#ebebeb] pt-2">
              <button
                type="button"
                onClick={() => setAdvancedOpen((v) => !v)}
                aria-expanded={advancedOpen}
                aria-controls="nav-advanced-items"
                className="mb-1 flex w-full items-center justify-between gap-2 rounded-[6px] px-2.5 py-1.5 text-left transition-colors hover:bg-[#f7f7f7]"
              >
                <span className="font-mono text-[10px] font-medium uppercase tracking-[0.06em] text-[#a1a1a1]">
                  Advanced &amp; frozen
                </span>
                <ChevronDown
                  className={`h-3.5 w-3.5 shrink-0 text-[#a1a1a1] transition-transform ${advancedOpen ? '' : '-rotate-90'}`}
                />
              </button>
              {advancedOpen && (
                <div id="nav-advanced-items" className="space-y-0.5">
                  {advancedItems.map((item) => {
                    const Icon = item.icon;
                    const active = page === item.id;
                    return (
                      <button
                        key={item.id}
                        onClick={() => jump(item.id)}
                        title={item.reason}
                        className={`flex w-full items-center gap-2.5 rounded-[6px] px-2.5 py-1.5 text-[13px] font-medium transition-colors ${
                          active ? 'bg-[#f2f2f2] text-[#171717]' : 'text-[#555] hover:bg-[#f7f7f7] hover:text-[#171717]'
                        }`}
                      >
                        <Icon className={`h-4 w-4 shrink-0 ${active ? 'text-[#0070f3]' : 'text-[#8f8f8f]'}`} />
                        <span className="min-w-0 flex-1 truncate text-left">{item.label}</span>
                        {item.frozen && (
                          <span
                            title="Frozen per docs/PRODUCT.md non-goals — no new feature work"
                            className="shrink-0 rounded border border-[#ebebeb] px-1 py-px font-mono text-[9px] font-medium uppercase tracking-wide text-[#a1a1a1]"
                          >
                            frozen
                          </span>
                        )}
                      </button>
                    );
                  })}
                  <p className="px-2.5 pt-1.5 pb-1 text-[10.5px] leading-snug text-[#b0b0b0]">
                    Power-user and frozen panels kept reachable. Frozen areas receive no new feature work.
                  </p>
                </div>
              )}
            </div>
          )}
        </nav>

        <div className="relative border-t border-[#ebebeb] bg-[#fafafa] px-3.5 py-3">
          <button
            type="button"
            onClick={() => (remoteHosts.length > 0 ? setHostsOpen((v) => !v) : jump('settings'))}
            className="mb-1.5 flex w-full items-center justify-between gap-2 rounded-[5px] py-0.5 font-mono text-[11.5px] font-medium text-[#171717] hover:text-[#0070f3]"
            title={remoteHosts.length > 0 ? 'Switch remote host' : 'Add remote hosts in Settings'}
          >
            <span className="flex min-w-0 items-center gap-2">
              <StatusDot active={!!telemetry} />
              <span className="truncate">{telemetry?.hostname || 'Connecting…'}</span>
            </span>
            {remoteHosts.length > 0 && <Server className="h-3 w-3 shrink-0 text-[#8f8f8f]" />}
          </button>
          {hostsOpen && remoteHosts.length > 0 && (
            <div className="absolute right-2 bottom-full left-2 z-40 mb-1 overflow-hidden rounded-[8px] border border-[#ebebeb] bg-white shadow-[0_8px_24px_rgba(0,0,0,0.12)]">
              <div className="border-b border-[#ebebeb] px-3 py-1.5 font-mono text-[10px] uppercase tracking-[0.06em] text-[#8f8f8f]">Remote Hosts</div>
              {remoteHosts.map((h) => (
                <a
                  key={h.id}
                  href={h.url}
                  target="_blank"
                  rel="noreferrer"
                  className="flex items-center justify-between gap-2 px-3 py-2 text-[12px] text-[#171717] hover:bg-[#fafafa]"
                >
                  <span className="truncate font-medium">{h.name}</span>
                  <ExternalLink className="h-3 w-3 shrink-0 text-[#8f8f8f]" />
                </a>
              ))}
              <button
                type="button"
                onClick={() => { setHostsOpen(false); jump('settings'); }}
                className="block w-full border-t border-[#ebebeb] px-3 py-1.5 text-left text-[11.5px] font-medium text-[#0070f3] hover:bg-[#fafafa]"
              >
                Manage hosts →
              </button>
            </div>
          )}
          <div className="flex items-center justify-between text-[11.5px] text-[#8f8f8f]">
            <span className="truncate font-mono">{user}</span>
            <div className="flex items-center gap-2">
              <button
                onClick={() => setDarkMode((v) => !v)}
                title={darkMode ? 'Switch to light mode' : 'Switch to dark mode'}
                className="rounded p-1 text-[#8f8f8f] hover:bg-[#f2f2f2] hover:text-[#171717]"
              >
                {darkMode ? <Sun className="h-3.5 w-3.5" /> : <Moon className="h-3.5 w-3.5" />}
              </button>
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
          <div className="relative flex items-center gap-2">
            {versionInfo?.update_available && (
              <button
                type="button"
                onClick={() => setUpdateOpen(true)}
                className="hidden h-7 items-center gap-1.5 rounded-full border border-[#bfdbfe] bg-[#eff6ff] px-2.5 text-[11.5px] font-medium text-[#1d4ed8] hover:bg-[#dbeafe] sm:inline-flex"
              >
                <span className="h-1.5 w-1.5 rounded-full bg-[#2563eb]" />
                Update {versionInfo.latest}
              </button>
            )}
            <button
              type="button"
              onClick={() => setShortcutsOpen(true)}
              title="Keyboard shortcuts (?)"
              className="hidden h-8 w-8 items-center justify-center rounded-[6px] border border-[#ebebeb] bg-white text-[#666] hover:border-[#d4d4d4] hover:text-[#171717] sm:inline-flex"
            >
              <Keyboard className="h-3.5 w-3.5" />
            </button>
            <button
              type="button"
              onClick={() => setBellOpen((v) => !v)}
              title="Notifications"
              className="relative inline-flex h-8 w-8 items-center justify-center rounded-[6px] border border-[#ebebeb] bg-white text-[#666] hover:border-[#d4d4d4] hover:text-[#171717]"
            >
              <Bell className="h-3.5 w-3.5" />
              {notifs.filter((n) => !n.read).length > 0 && (
                <span className="absolute -top-1 -right-1 flex h-4 min-w-[16px] items-center justify-center rounded-full bg-[#c50000] px-1 font-mono text-[9.5px] font-semibold text-white">
                  {notifs.filter((n) => !n.read).length}
                </span>
              )}
            </button>
            {bellOpen && (
              <div className="absolute top-10 right-0 z-40 w-80 overflow-hidden rounded-[10px] border border-[#ebebeb] bg-white shadow-[0_12px_32px_rgba(0,0,0,0.14)]">
                <div className="flex items-center justify-between border-b border-[#ebebeb] px-3.5 py-2">
                  <span className="text-[12.5px] font-semibold text-[#171717]">Notifications</span>
                  <button
                    type="button"
                    onClick={async () => {
                      await Promise.all(notifs.filter((n) => !n.read).map((n) => api(`/api/notifications/${encodeURIComponent(n.id)}/read`, { method: 'POST' }).catch(() => {})));
                      setNotifs((p) => p.map((n) => ({ ...n, read: true })));
                    }}
                    className="text-[11px] font-medium text-[#0070f3] hover:underline"
                  >
                    Mark all read
                  </button>
                </div>
                <div className="max-h-72 divide-y divide-[#ebebeb] overflow-y-auto">
                  {notifs.length === 0 ? (
                    <div className="px-4 py-6 text-center text-[12px] text-[#8f8f8f]">No notifications.</div>
                  ) : notifs.slice(0, 8).map((n) => (
                    <div key={n.id} className={`px-3.5 py-2.5 text-[12px] ${n.read ? 'opacity-70' : ''}`}>
                      <div className="font-medium text-[#171717]">{n.title}</div>
                      <div className="mt-0.5 text-[#666]">{n.detail}</div>
                    </div>
                  ))}
                </div>
              </div>
            )}
            <button
              onClick={() => { setCmdQuery(''); setCmdOpen(true); }}
              className="inline-flex h-8 items-center gap-3 rounded-[6px] border border-[#ebebeb] bg-white px-2.5 text-[12px] text-[#8f8f8f] shadow-[0_1px_1px_rgba(0,0,0,0.03)] hover:border-[#d4d4d4] hover:text-[#171717]"
            >
              <span className="inline-flex items-center gap-1.5"><Search className="h-3.5 w-3.5" /> Jump to…</span>
              <kbd className="rounded border border-[#ebebeb] bg-[#fafafa] px-1.5 py-0.5 font-mono text-[10px] text-[#666]">Ctrl K</kbd>
            </button>
          </div>
        </header>

        <main className="mx-auto w-full max-w-[1360px] flex-1 px-4 py-5 pb-20 md:px-6 md:pb-8">
          {telemetry?.reboot_required && (
            <div className="mb-4 flex flex-wrap items-center justify-between gap-2 rounded-[8px] border border-[#fde68a] bg-[#fffbeb] px-3.5 py-2 text-[12.5px] text-[#92400e]">
              <span>A system reboot is required to finish applying kernel or security updates.</span>
              <button type="button" onClick={() => jump('packages')} className="font-semibold underline hover:no-underline">
                Open Packages &amp; Power →
              </button>
            </div>
          )}
          <ErrorBoundary resetKey={page}>
          <React.Suspense fallback={<div className="py-10 text-center text-[13px] text-[#8f8f8f]">Loading…</div>}>
          {page === 'overview' && <OverviewPage telemetry={telemetry} history={history} onJump={jump} />}
          {page === 'apps' && <AppStorePage toast={toast} onJump={jump} />}
          {page === 'containers' && <ContainersPage toast={toast} onJump={jump} />}
          {page === 'databases' && <DatabasesPage toast={toast} onJump={jump} />}
          {page === 'deploys' && <DeploysPage toast={toast} />}
          {page === 'tunnels' && <DomainsPage toast={toast} onJump={jump} onProfileChange={refreshProfile} />}
          {page === 'monitors' && <MonitorsPage toast={toast} />}
          {page === 'security' && <SecurityPage toast={toast} />}
          {page === 'processes' && <ProcessesPage toast={toast} />}
          {page === 'logs' && <SystemLogsPage toast={toast} />}
          {page === 'firewall' && <FirewallPage toast={toast} />}
          {page === 'services' && <ServicesPage toast={toast} />}
          {page === 'packages' && <PackagesPage toast={toast} />}
          {page === 'files' && <FilesPage toast={toast} />}
          {page === 'backups' && <BackupsPage toast={toast} />}
          {page === 'terminal' && <TerminalPage />}
          {page === 'cron' && <CronPage toast={toast} />}
          {page === 'hardware' && <HardwarePage />}
          {page === 'agents' && <AgentsPage toast={toast} notifications={approvalNotifications} />}
          {page === 'activity' && <ActivityPage />}
          {page === 'settings' && <SettingsPage toast={toast} onProfileChange={refreshProfile} />}
          {page === 'sites' && <SitesPage toast={toast} />}
          </React.Suspense>
          </ErrorBoundary>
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
        ] as [PageId, string, React.ComponentType<{ className?: string }>][]).map(([id, label, Icon]) => (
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
                placeholder="Search pages, sites, deploys, cron jobs, backups…"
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
              {!cmdQuery.trim() && (
                <>
                  <div className="mt-1.5 border-t border-[#ebebeb] px-3 pt-2 pb-1 font-mono text-[10px] uppercase tracking-[0.06em] text-[#8f8f8f]">
                    Quick Actions
                  </div>
                  {[
                    { label: 'Deploy an App', hint: 'App Store', run: () => jump('apps') },
                    { label: 'Create Website / SSL', hint: 'Websites', run: () => jump('sites') },
                    { label: 'Create Backup Snapshot', hint: 'Backups', run: () => jump('backups') },
                    { label: 'Open Web Terminal', hint: 'Shell', run: () => jump('terminal') },
                    { label: darkMode ? 'Switch to Light Mode' : 'Switch to Dark Mode', hint: 'Theme', run: () => { setDarkMode((v) => !v); setCmdOpen(false); } },
                    { label: 'Keyboard Shortcuts', hint: '?', run: () => { setCmdOpen(false); setShortcutsOpen(true); } },
                  ].map((qa) => (
                    <button
                      key={qa.label}
                      onClick={qa.run}
                      className="flex w-full items-center justify-between rounded-[6px] px-3 py-1.5 text-[12.5px] text-[#4d4d4d] hover:bg-[#f2f2f2] hover:text-[#171717]"
                    >
                      <span>{qa.label}</span>
                      <span className="font-mono text-[10.5px] text-[#8f8f8f]">{qa.hint}</span>
                    </button>
                  ))}
                </>
              )}
              {searchHits.length > 0 && (
                <>
                  <div className="mt-1.5 border-t border-[#ebebeb] px-3 pt-2 pb-1 font-mono text-[10px] uppercase tracking-[0.06em] text-[#8f8f8f]">
                    Resources
                  </div>
                  {searchHits.map((h, i) => (
                    <button
                      key={`${h.kind}-${h.label}-${i}`}
                      onClick={() => jump(h.page)}
                      className="flex w-full items-center justify-between gap-2 rounded-[6px] px-3 py-2 text-left text-[13px] text-[#171717] hover:bg-[#f2f2f2]"
                    >
                      <span className="min-w-0 truncate">
                        <span className="font-medium">{h.label}</span>
                        {h.detail && <span className="ml-2 text-[11.5px] text-[#8f8f8f]">{h.detail}</span>}
                      </span>
                      <span className="shrink-0 font-mono text-[11px] text-[#8f8f8f]">{h.kind}</span>
                    </button>
                  ))}
                </>
              )}
            </div>
          </div>
        </div>
      )}

      {shortcutsOpen && (
        <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/30 p-4 backdrop-blur-[2px]" onClick={() => setShortcutsOpen(false)}>
          <div className="w-full max-w-sm overflow-hidden rounded-[12px] border border-[#ebebeb] bg-white shadow-[0_12px_36px_rgba(0,0,0,0.16)]" onClick={(e) => e.stopPropagation()}>
            <div className="flex items-center justify-between border-b border-[#ebebeb] px-4 py-3">
              <span className="text-[14px] font-semibold text-[#171717]">Keyboard Shortcuts</span>
              <button onClick={() => setShortcutsOpen(false)} className="rounded p-1 text-[#8f8f8f] hover:bg-[#f2f2f2]"><X className="h-4 w-4" /></button>
            </div>
            <div className="divide-y divide-[#ebebeb] px-4 py-1 text-[13px]">
              {[
                ['Ctrl + K', 'Command palette & global search'],
                ['?', 'Toggle this shortcut guide'],
                ['Ctrl + S', 'Save file inside editor'],
                ['Esc', 'Close active modal / drawer'],
              ].map(([k, desc]) => (
                <div key={k} className="flex items-center justify-between py-2.5">
                  <span className="text-[#4d4d4d]">{desc}</span>
                  <kbd className="rounded border border-[#ebebeb] bg-[#fafafa] px-2 py-0.5 font-mono text-[11px] text-[#171717]">{k}</kbd>
                </div>
              ))}
            </div>
          </div>
        </div>
      )}

      {updateOpen && versionInfo && (
        <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/30 p-4 backdrop-blur-[2px]" onClick={() => setUpdateOpen(false)}>
          <div className="w-full max-w-lg overflow-hidden rounded-[12px] border border-[#ebebeb] bg-white shadow-[0_12px_36px_rgba(0,0,0,0.16)]" onClick={(e) => e.stopPropagation()}>
            <div className="flex items-center justify-between border-b border-[#ebebeb] px-5 py-3.5">
              <span className="text-[14.5px] font-semibold text-[#171717]">Update available: {versionInfo.latest}</span>
              <button onClick={() => setUpdateOpen(false)} className="rounded p-1 text-[#8f8f8f] hover:bg-[#f2f2f2]"><X className="h-4 w-4" /></button>
            </div>
            <div className="space-y-3 p-5 text-[13px]">
              <div className="font-mono text-[12px] text-[#666]">Current: v{versionInfo.current} → Latest: {versionInfo.latest}</div>
              {versionInfo.notes && (
                <pre className="max-h-56 overflow-auto whitespace-pre-wrap rounded-[8px] border border-[#ebebeb] bg-[#fafafa] p-3 font-mono text-[11.5px] text-[#333]">{versionInfo.notes}</pre>
              )}
              <div className="flex items-center justify-end gap-2 pt-2">
                <a href={versionInfo.release_url} target="_blank" rel="noreferrer" className="inline-flex h-8 items-center gap-1.5 rounded-[6px] bg-[#171717] px-3 text-[13px] font-medium text-white hover:bg-[#2b2b2b]">
                  View Release <ExternalLink className="h-3.5 w-3.5" />
                </a>
              </div>
            </div>
          </div>
        </div>
      )}

      <ToastStack items={toasts} />
    </div>
  );
}
