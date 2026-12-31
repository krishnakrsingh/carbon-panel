import React, { useCallback, useEffect, useMemo, useState } from 'react';
import {
  Bell,
  Bot,
  ChevronDown,
  ExternalLink,
  GitBranch,
  History,
  Keyboard,
  Layers,
  LayoutDashboard,
  Menu,
  Moon,
  Pause,
  Play,
  Search,
  Server,
  ShieldAlert,
  ShieldCheck,
  Sun,
  TerminalSquare,
  X,
} from 'lucide-react';
import { api, errMsg, setAuthExpiredHandler, type PageId, type ToastItem } from './lib/api';
import { Callout, Kbd, StatusDot, ToastStack } from './components/UI';
import { LoginScreen, SetupScreen, type SetupCompletion } from './features/auth';
import { ErrorBoundary } from './app/ErrorBoundary';
import {
  NAV_GROUPS,
  RESOURCE_TAB_IDS,
  SEARCHABLE_ROUTES,
  activeSidebarId,
  type NavItem,
} from './app/nav';
import { navigateToPage, readCurrentPage } from './app/router';
import { useTelemetryStream } from './app/useTelemetryStream';
import { useApprovalNotifications } from './features/agents/useApprovalNotifications';
import { GlobalApprovalModal } from './features/agents/GlobalApprovalModal';
import { agentsApi } from './features/agents/api';
import { ResourcesHub } from './pages/ResourcesHub';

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

// Route-level code splitting for primary & secondary pages.
const OverviewPage = React.lazy(() => import('./pages/OverviewPage').then((m) => ({ default: m.OverviewPage })));
const AgentsPage = React.lazy(() => import('./pages/AgentsPage').then((m) => ({ default: m.AgentsPage })));
const FirewallPage = React.lazy(() => import('./pages/FirewallPage').then((m) => ({ default: m.FirewallPage })));
const PackagesPage = React.lazy(() => import('./pages/PackagesPage').then((m) => ({ default: m.PackagesPage })));
const ProcessesPage = React.lazy(() => import('./pages/ProcessesPage').then((m) => ({ default: m.ProcessesPage })));
const ServicesPage = React.lazy(() => import('./pages/ServicesPage').then((m) => ({ default: m.ServicesPage })));
const SystemLogsPage = React.lazy(() => import('./pages/SystemLogsPage').then((m) => ({ default: m.SystemLogsPage })));
const ActivityPage = React.lazy(() => import('./pages/ActivityPage').then((m) => ({ default: m.ActivityPage })));
const RecoveryPage = React.lazy(() => import('./pages/RecoveryPage').then((m) => ({ default: m.RecoveryPage })));
const CronPage = React.lazy(() => import('./pages/CronPage').then((m) => ({ default: m.CronPage })));
const DeploysPage = React.lazy(() => import('./pages/ProjectsPage').then((m) => ({ default: m.ProjectsPage })));
const HardwarePage = React.lazy(() => import('./pages/HardwarePage').then((m) => ({ default: m.HardwarePage })));
const SettingsPage = React.lazy(() => import('./pages/SettingsPage').then((m) => ({ default: m.SettingsPage })));
const TerminalPage = React.lazy(() => import('./pages/TerminalPage').then((m) => ({ default: m.TerminalPage })));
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
  const [pausedAll, setPausedAll] = useState(false);
  const [pauseBusy, setPauseBusy] = useState(false);
  const [darkMode, setDarkMode] = useState<boolean>(() => {
    try {
      return localStorage.getItem('carbon-theme') !== 'light';
    } catch {
      return true;
    }
  });
  const [toasts, setToasts] = useState<ToastItem[]>([]);

  useEffect(() => {
    document.documentElement.classList.toggle('dark', darkMode);
    try {
      localStorage.setItem('carbon-theme', darkMode ? 'dark' : 'light');
    } catch {
      /* ignore */
    }
    const meta = document.querySelector('meta[name="theme-color"]');
    if (meta) meta.setAttribute('content', darkMode ? '#09090b' : '#fafafa');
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
      if (p.some((x) => x.message === message && x.kind === kind)) return p;
      return [...p.slice(-2), { id, message, kind }];
    });
    setTimeout(() => setToasts((p) => p.filter((x) => x.id !== id)), 3500);
  }, []);

  const approvalNotifications = useApprovalNotifications({ enabled: !!user, onToast: toast });

  const refreshProfile = useCallback(() => {
    api<{ exposure_mode?: 'direct' | 'tunnel'; cloudflare_enabled?: boolean }>('/api/system/profile')
      .then((p) =>
        setProfile({
          exposure_mode: p.exposure_mode === 'tunnel' ? 'tunnel' : 'direct',
          cloudflare_enabled: !!p.cloudflare_enabled,
        }),
      )
      .catch(() => {});
  }, []);

  const refreshPauseState = useCallback(() => {
    agentsApi
      .getPauseState()
      .then((s) => setPausedAll(!!s?.paused_all))
      .catch(() => {});
  }, []);

  const togglePauseAll = useCallback(async () => {
    setPauseBusy(true);
    try {
      const next = !pausedAll;
      const res = await agentsApi.setPaused(next);
      setPausedAll(!!res?.paused_all);
      toast(
        res?.paused_all
          ? 'Agent access paused — all MCP calls blocked'
          : 'Agent access resumed',
        res?.paused_all ? 'warn' : 'ok',
      );
    } catch (e: unknown) {
      toast(errMsg(e, 'Could not update agent pause state'), 'err');
    } finally {
      setPauseBusy(false);
    }
  }, [pausedAll, toast]);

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
    refreshPauseState();
  }, [user, refreshPauseState]);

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
      if (e.key === 'Escape') {
        setCmdOpen(false);
        setShortcutsOpen(false);
        setBellOpen(false);
        setHostsOpen(false);
      }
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
    const primary = NAV_GROUPS.filter((g) => !g.advanced)
      .map((g) => ({
        ...g,
        items: g.items.filter((item) => !item.advanced && isVisible(item)),
      }))
      .filter((g) => g.items.length > 0);
    const advanced = NAV_GROUPS.filter((g) => g.advanced)
      .flatMap((g) => g.items)
      .filter(isVisible);
    return { primaryGroups: primary, advancedItems: advanced };
  }, [telemetry?.wireless_iface]);

  const [advancedOpen, setAdvancedOpen] = useState<boolean>(() =>
    NAV_GROUPS.some((g) => g.advanced && g.items.some((i) => i.id === readCurrentPage())),
  );
  useEffect(() => {
    if (advancedItems.some((i) => i.id === page)) setAdvancedOpen(true);
  }, [page, advancedItems]);

  const searchable = useMemo(
    () =>
      SEARCHABLE_ROUTES.filter((i) => i.id !== 'hardware' || !!telemetry?.wireless_iface).map((i) =>
        i.id === 'tunnels' ? { ...i, label: edgeLabel } : i,
      ),
    [edgeLabel, telemetry?.wireless_iface],
  );

  const cmdMatches = useMemo(() => {
    const q = cmdQuery.toLowerCase();
    return searchable.filter(
      (i) => !q || i.label.toLowerCase().includes(q) || i.group.toLowerCase().includes(q),
    );
  }, [cmdQuery, searchable]);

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
        body: JSON.stringify({
          username: loginUser.trim(),
          password: loginPass,
          ...(needTotp ? { totp_code: loginTotp.trim() } : {}),
        }),
      });
      setUser(res.username || loginUser.trim());
      refreshProfile();
    } catch (err: unknown) {
      const e2 = err as { data?: { totp_required?: boolean }; message?: string };
      if (e2.data?.totp_required) {
        setNeedTotp(true);
        setLoginErr('Two-factor enabled: enter the 6-digit authenticator code (or a recovery code).');
      } else {
        setLoginErr(e2.message || 'Invalid credentials');
      }
    } finally {
      setLoginBusy(false);
    }
  };

  if (!authReady) {
    return (
      <div className="flex h-screen items-center justify-center bg-canvas text-[13px] text-fg-muted">
        Loading Carbon…
      </div>
    );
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
      const e2 = err as { message?: string };
      setSetupErr(e2.message || 'Setup failed');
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

  const sidebarActive = activeSidebarId(page);
  const currentRouteMeta = searchable.find((i) => i.id === page);
  const isResourcePage = RESOURCE_TAB_IDS.has(page);
  const unreadNotifs = notifs.filter((n) => !n.read).length;

  return (
    <div className="flex min-h-screen bg-canvas text-fg">
      {/* Sidebar backdrop on mobile */}
      {sidebarOpen && (
        <div
          className="fixed inset-0 z-30 bg-black/50 backdrop-blur-[1px] md:hidden"
          onClick={() => setSidebarOpen(false)}
          aria-hidden="true"
        />
      )}

      {/* Sidebar */}
      <aside
        className={`fixed inset-y-0 left-0 z-40 flex w-[228px] shrink-0 flex-col border-r border-line bg-surface transition-transform md:sticky md:top-0 md:h-screen md:translate-x-0 ${
          sidebarOpen ? 'translate-x-0 shadow-2xl' : '-translate-x-full'
        }`}
      >
        <div className="flex h-12 items-center justify-between border-b border-line px-3.5">
          <button
            type="button"
            onClick={() => jump('overview')}
            className="flex min-w-0 items-center gap-2.5 text-left"
          >
            <img src="/logo.jpg" alt="Carbon" className="h-6 w-6 rounded-[6px] border border-line object-cover" />
            <div className="min-w-0">
              <div className="text-[13px] font-semibold leading-none tracking-[-0.02em] text-fg">Carbon</div>
              <div className="mt-0.5 truncate font-mono text-[10px] text-fg-muted">Agent Control Plane</div>
            </div>
          </button>
          <button
            type="button"
            onClick={() => setSidebarOpen(false)}
            aria-label="Close sidebar"
            className="rounded p-1 text-fg-muted hover:bg-surface-hover hover:text-fg md:hidden"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        <nav className="flex-1 overflow-y-auto px-2 py-3" aria-label="Primary navigation">
          {primaryGroups.map((g, gi) => (
            <div key={g.label} className={gi > 0 ? 'mt-5' : ''}>
              <div className="mb-1 px-2.5 font-mono text-[10px] font-semibold uppercase tracking-[0.07em] text-fg-faint">
                {g.label}
              </div>
              <div className="space-y-0.5">
                {g.items.map((item) => {
                  const Icon = item.icon;
                  const active = sidebarActive === item.id;
                  const showApprovalBadge = item.id === 'agents' && approvalNotifications.pendingCount > 0;
                  return (
                    <button
                      key={item.id}
                      type="button"
                      onClick={() => jump(item.id)}
                      title={item.reason}
                      className={`flex w-full items-center gap-2.5 rounded-[6px] px-2.5 py-1.5 text-[13px] font-medium transition-colors ${
                        active
                          ? 'bg-surface-active text-fg'
                          : 'text-fg-secondary hover:bg-surface-hover hover:text-fg'
                      }`}
                    >
                      <Icon className={`h-4 w-4 shrink-0 ${active ? 'text-fg' : 'text-fg-faint'}`} />
                      <span className="min-w-0 truncate">{item.label}</span>
                      {showApprovalBadge && (
                        <span
                          className="ml-auto inline-flex h-4 min-w-[16px] shrink-0 items-center justify-center rounded-full bg-warn-subtle border border-warn-border px-1 font-mono text-[10px] font-semibold leading-none text-warn tabular-nums"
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

          {/* Quick system utilities (keeps sidebar lean while keeping security/shell 1 click away) */}
          <div className="mt-3 space-y-0.5 border-t border-line-subtle pt-2.5">
            <button
              type="button"
              onClick={() => jump('security')}
              className={`flex w-full items-center gap-2.5 rounded-[6px] px-2.5 py-1.5 text-[12.5px] font-medium transition-colors ${
                page === 'security'
                  ? 'bg-surface-active text-fg'
                  : 'text-fg-muted hover:bg-surface-hover hover:text-fg'
              }`}
            >
              <ShieldCheck className={`h-3.5 w-3.5 shrink-0 ${page === 'security' ? 'text-fg' : 'text-fg-faint'}`} />
              <span className="min-w-0 truncate">Security Center</span>
            </button>
            <button
              type="button"
              onClick={() => jump('terminal')}
              className={`flex w-full items-center gap-2.5 rounded-[6px] px-2.5 py-1.5 text-[12.5px] font-medium transition-colors ${
                page === 'terminal'
                  ? 'bg-surface-active text-fg'
                  : 'text-fg-muted hover:bg-surface-hover hover:text-fg'
              }`}
            >
              <TerminalSquare className={`h-3.5 w-3.5 shrink-0 ${page === 'terminal' ? 'text-fg' : 'text-fg-faint'}`} />
              <span className="min-w-0 truncate">Terminal</span>
            </button>
          </div>

          {advancedItems.length > 0 && (
            <div className="mt-4 border-t border-line pt-2">
              <button
                type="button"
                onClick={() => setAdvancedOpen((v) => !v)}
                aria-expanded={advancedOpen}
                aria-controls="nav-advanced-items"
                className="mb-1 flex w-full items-center justify-between gap-2 rounded-[6px] px-2.5 py-1.5 text-left transition-colors hover:bg-surface-hover"
              >
                <span className="font-mono text-[10px] font-semibold uppercase tracking-[0.07em] text-fg-faint">
                  Advanced &amp; frozen
                </span>
                <ChevronDown
                  className={`h-3.5 w-3.5 shrink-0 text-fg-faint transition-transform ${advancedOpen ? '' : '-rotate-90'}`}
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
                        type="button"
                        onClick={() => jump(item.id)}
                        title={item.reason}
                        className={`flex w-full items-center gap-2.5 rounded-[6px] px-2.5 py-1.5 text-[12.5px] font-medium transition-colors ${
                          active
                            ? 'bg-surface-active text-fg'
                            : 'text-fg-muted hover:bg-surface-hover hover:text-fg'
                        }`}
                      >
                        <Icon className={`h-3.5 w-3.5 shrink-0 ${active ? 'text-fg' : 'text-fg-faint'}`} />
                        <span className="min-w-0 flex-1 truncate text-left">{item.label}</span>
                        {item.frozen && (
                          <span
                            title="Frozen per docs/PRODUCT.md non-goals — no new feature work"
                            className="shrink-0 rounded border border-line px-1 py-px font-mono text-[9px] font-medium uppercase tracking-wide text-fg-faint"
                          >
                            frozen
                          </span>
                        )}
                      </button>
                    );
                  })}
                  <p className="px-2.5 pt-1.5 pb-1 text-[10.5px] leading-snug text-fg-faint">
                    Power-user and frozen panels kept reachable. No new feature work.
                  </p>
                </div>
              )}
            </div>
          )}
        </nav>

        <div className="relative border-t border-line bg-surface-muted px-3 py-2.5">
          <button
            type="button"
            onClick={() => (remoteHosts.length > 0 ? setHostsOpen((v) => !v) : jump('settings'))}
            className="mb-1.5 flex w-full items-center justify-between gap-2 rounded-[5px] py-0.5 font-mono text-[11.5px] font-medium text-fg hover:text-accent"
            title={remoteHosts.length > 0 ? 'Switch remote host' : 'Add remote hosts in Settings'}
          >
            <span className="flex min-w-0 items-center gap-2">
              <StatusDot active={!!telemetry} />
              <span className="truncate">{telemetry?.hostname || 'Connecting…'}</span>
            </span>
            {remoteHosts.length > 0 && <Server className="h-3 w-3 shrink-0 text-fg-muted" />}
          </button>
          {hostsOpen && remoteHosts.length > 0 && (
            <div className="absolute right-2 bottom-full left-2 z-40 mb-1 overflow-hidden rounded-[8px] border border-line bg-surface shadow-[0_12px_32px_rgba(0,0,0,0.4)]">
              <div className="border-b border-line px-3 py-1.5 font-mono text-[10px] uppercase tracking-[0.06em] text-fg-muted">
                Remote Hosts
              </div>
              {remoteHosts.map((h) => (
                <a
                  key={h.id}
                  href={h.url}
                  target="_blank"
                  rel="noreferrer"
                  className="flex items-center justify-between gap-2 px-3 py-2 text-[12px] text-fg hover:bg-surface-hover"
                >
                  <span className="truncate font-medium">{h.name}</span>
                  <ExternalLink className="h-3 w-3 shrink-0 text-fg-muted" />
                </a>
              ))}
              <button
                type="button"
                onClick={() => { setHostsOpen(false); jump('settings'); }}
                className="block w-full border-t border-line px-3 py-1.5 text-left text-[11.5px] font-medium text-accent hover:bg-surface-hover"
              >
                Manage hosts →
              </button>
            </div>
          )}
          <div className="flex items-center justify-between text-[11.5px] text-fg-muted">
            <span className="truncate font-mono">{user}</span>
            <div className="flex items-center gap-1.5">
              <button
                type="button"
                onClick={() => setDarkMode((v) => !v)}
                aria-label={darkMode ? 'Switch to light mode' : 'Switch to dark mode'}
                title={darkMode ? 'Switch to light mode' : 'Switch to dark mode'}
                className="rounded p-1 text-fg-muted hover:bg-surface-hover hover:text-fg"
              >
                {darkMode ? <Sun className="h-3.5 w-3.5" /> : <Moon className="h-3.5 w-3.5" />}
              </button>
              <button
                type="button"
                onClick={async () => {
                  await api('/api/auth/logout', { method: 'POST' }).catch(() => {});
                  setUser(null);
                }}
                className="text-[11.5px] font-medium text-fg-secondary hover:text-fg"
              >
                Sign out
              </button>
            </div>
          </div>
        </div>
      </aside>

      {/* Main */}
      <div className="flex min-w-0 flex-1 flex-col">
        <header className="sticky top-0 z-20 flex h-12 items-center justify-between gap-2 border-b border-line bg-canvas/85 px-4 backdrop-blur-md md:px-6">
          <div className="flex min-w-0 items-center gap-2.5">
            <button
              type="button"
              onClick={() => setSidebarOpen(true)}
              aria-label="Open menu"
              className="rounded-[6px] p-1.5 text-fg-secondary hover:bg-surface-hover md:hidden"
            >
              <Menu className="h-4 w-4" />
            </button>
            <div className="flex min-w-0 items-center gap-1.5 text-[12.5px]">
              <span className="hidden text-fg-muted sm:inline">{currentRouteMeta?.group || 'Control'}</span>
              <span className="hidden text-fg-faint sm:inline">/</span>
              <span className="truncate font-semibold text-fg">{currentRouteMeta?.label || 'Home'}</span>
            </div>
          </div>

          <div className="relative flex items-center gap-1.5 sm:gap-2">
            {approvalNotifications.pendingCount > 0 && (
              <button
                type="button"
                onClick={() => jump('agents')}
                className="inline-flex h-7 items-center gap-1.5 rounded-full border border-warn-border bg-warn-subtle px-2.5 text-[11.5px] font-semibold text-warn transition-colors hover:brightness-95 dark:hover:brightness-110"
              >
                <StatusDot warn pulse />
                <ShieldAlert className="h-3.5 w-3.5" />
                <span className="tabular-nums">{approvalNotifications.pendingCount} pending</span>
              </button>
            )}

            {/* Global kill-switch / pause toggle */}
            <button
              type="button"
              disabled={pauseBusy}
              onClick={togglePauseAll}
              title={pausedAll ? 'Resume all MCP agent access' : 'Emergency pause: block all MCP agent calls'}
              className={`inline-flex h-7 items-center gap-1.5 rounded-full border px-2.5 font-mono text-[10.5px] font-semibold uppercase tracking-[0.04em] transition-colors disabled:opacity-60 ${
                pausedAll
                  ? 'border-danger-border bg-danger-subtle text-danger'
                  : 'border-ok-border bg-ok-subtle text-ok hover:border-danger-border hover:bg-danger-subtle hover:text-danger'
              }`}
            >
              {pausedAll ? (
                <>
                  <Play className="h-3 w-3" />
                  <span className="hidden sm:inline">Paused</span>
                </>
              ) : (
                <>
                  <StatusDot active />
                  <span className="hidden sm:inline">Agents Live</span>
                  <Pause className="h-3 w-3 sm:hidden" />
                </>
              )}
            </button>

            {versionInfo?.update_available && (
              <button
                type="button"
                onClick={() => setUpdateOpen(true)}
                className="hidden h-7 items-center gap-1.5 rounded-full border border-accent-border bg-accent-subtle px-2.5 text-[11px] font-medium text-accent hover:brightness-95 lg:inline-flex"
              >
                <span className="h-1.5 w-1.5 rounded-full bg-accent" />
                v{versionInfo.latest}
              </button>
            )}

            <button
              type="button"
              onClick={() => { setCmdQuery(''); setCmdOpen(true); }}
              className="inline-flex h-7 items-center gap-2 rounded-[6px] border border-line bg-surface px-2 text-[12px] text-fg-muted transition-colors hover:border-line-strong hover:text-fg"
            >
              <Search className="h-3.5 w-3.5" />
              <span className="hidden md:inline">Jump to…</span>
              <Kbd className="hidden md:inline-flex">⌘K</Kbd>
            </button>

            <button
              type="button"
              onClick={() => setShortcutsOpen(true)}
              aria-label="Keyboard shortcuts"
              title="Keyboard shortcuts (?)"
              className="hidden h-7 w-7 items-center justify-center rounded-[6px] border border-line bg-surface text-fg-muted hover:border-line-strong hover:text-fg sm:inline-flex"
            >
              <Keyboard className="h-3.5 w-3.5" />
            </button>

            <button
              type="button"
              onClick={() => setBellOpen((v) => !v)}
              aria-label="Notifications"
              title="Notifications"
              className="relative inline-flex h-7 w-7 items-center justify-center rounded-[6px] border border-line bg-surface text-fg-muted hover:border-line-strong hover:text-fg"
            >
              <Bell className="h-3.5 w-3.5" />
              {unreadNotifs > 0 && (
                <span className="absolute -top-1 -right-1 flex h-3.5 min-w-[14px] items-center justify-center rounded-full bg-danger px-1 font-mono text-[9px] font-semibold text-white tabular-nums">
                  {unreadNotifs}
                </span>
              )}
            </button>

            {bellOpen && (
              <div className="absolute top-9 right-0 z-40 w-80 overflow-hidden rounded-[10px] border border-line bg-surface shadow-[0_16px_40px_rgba(0,0,0,0.45)]">
                <div className="flex items-center justify-between border-b border-line px-3.5 py-2">
                  <span className="text-[12.5px] font-semibold text-fg">Notifications</span>
                  <button
                    type="button"
                    onClick={async () => {
                      await Promise.all(
                        notifs
                          .filter((n) => !n.read)
                          .map((n) => api(`/api/notifications/${encodeURIComponent(n.id)}/read`, { method: 'POST' }).catch(() => {})),
                      );
                      setNotifs((p) => p.map((n) => ({ ...n, read: true })));
                    }}
                    className="text-[11px] font-medium text-accent hover:underline"
                  >
                    Mark all read
                  </button>
                </div>
                <div className="max-h-72 divide-y divide-line overflow-y-auto">
                  {notifs.length === 0 ? (
                    <div className="px-4 py-6 text-center text-[12px] text-fg-muted">No notifications.</div>
                  ) : (
                    notifs.slice(0, 8).map((n) => (
                      <div key={n.id} className={`px-3.5 py-2.5 text-[12px] ${n.read ? 'opacity-65' : ''}`}>
                        <div className="font-medium text-fg">{n.title}</div>
                        <div className="mt-0.5 text-fg-muted">{n.detail}</div>
                      </div>
                    ))
                  )}
                </div>
              </div>
            )}
          </div>
        </header>

        {/* Global paused kill-switch banner */}
        {pausedAll && (
          <div className="border-b border-danger-border bg-danger-subtle px-4 py-2 md:px-6">
            <div className="mx-auto flex max-w-[1360px] flex-wrap items-center justify-between gap-2 text-[12.5px] text-danger">
              <span className="flex items-center gap-2 font-medium">
                <StatusDot danger pulse />
                All MCP agent access is paused. Every incoming tool call is blocked until you resume.
              </span>
              <button
                type="button"
                disabled={pauseBusy}
                onClick={togglePauseAll}
                className="rounded-[5px] border border-danger-border bg-surface px-2.5 py-1 text-[11.5px] font-semibold text-danger hover:bg-surface-hover disabled:opacity-50"
              >
                Resume agent access
              </button>
            </div>
          </div>
        )}

        <main className="mx-auto w-full max-w-[1360px] flex-1 px-4 py-5 pb-20 md:px-6 md:pb-8">
          {telemetry?.reboot_required && (
            <Callout
              tone="warn"
              className="mb-4"
              action={
                <button
                  type="button"
                  onClick={() => jump('packages')}
                  className="font-semibold underline hover:no-underline"
                >
                  Packages &amp; Power →
                </button>
              }
            >
              A system reboot is required to finish applying kernel or security updates.
            </Callout>
          )}
          <ErrorBoundary resetKey={page}>
            <React.Suspense
              fallback={<div className="py-10 text-center text-[13px] text-fg-muted">Loading…</div>}
            >
              {page === 'overview' && (
                <OverviewPage
                  telemetry={telemetry}
                  history={history}
                  onJump={jump}
                  pausedAll={pausedAll}
                  onTogglePause={togglePauseAll}
                  pendingApprovals={approvalNotifications.approvals.filter((a) => a.status === 'pending')}
                />
              )}
              {isResourcePage && (
                <ResourcesHub
                  activeTab={page}
                  edgeLabel={edgeLabel}
                  toast={toast}
                  onJump={jump}
                  onProfileChange={refreshProfile}
                />
              )}
              {page === 'deploys' && <DeploysPage toast={toast} />}
              {page === 'monitors' && <MonitorsPage toast={toast} />}
              {page === 'security' && <SecurityPage toast={toast} />}
              {page === 'processes' && <ProcessesPage toast={toast} />}
              {page === 'logs' && <SystemLogsPage toast={toast} />}
              {page === 'firewall' && <FirewallPage toast={toast} />}
              {page === 'services' && <ServicesPage toast={toast} />}
              {page === 'packages' && <PackagesPage toast={toast} />}
              {page === 'recovery' && <RecoveryPage toast={toast} />}
              {page === 'terminal' && <TerminalPage />}
              {page === 'cron' && <CronPage toast={toast} />}
              {page === 'hardware' && <HardwarePage />}
              {page === 'agents' && (
                <AgentsPage
                  toast={toast}
                  notifications={approvalNotifications}
                  onPauseChange={setPausedAll}
                />
              )}
              {page === 'activity' && <ActivityPage />}
              {page === 'settings' && <SettingsPage toast={toast} onProfileChange={refreshProfile} />}
            </React.Suspense>
          </ErrorBoundary>
        </main>
      </div>

      {/* Mobile Bottom Nav */}
      <nav className="fixed inset-x-0 bottom-0 z-30 grid h-14 grid-cols-5 border-t border-line bg-surface md:hidden">
        {([
          ['overview', 'Home', LayoutDashboard],
          ['agents', 'Agents', Bot],
          ['deploys', 'Projects', GitBranch],
          ['containers', 'Resources', Layers],
          ['recovery', 'Recovery', History],
        ] as [PageId, string, React.ComponentType<{ className?: string }>][]).map(([id, label, Icon]) => {
          const isActive = sidebarActive === id;
          return (
            <button
              key={id}
              type="button"
              onClick={() => jump(id)}
              className={`flex flex-col items-center justify-center gap-0.5 text-[10px] font-medium ${
                isActive ? 'text-fg' : 'text-fg-muted'
              }`}
            >
              <Icon className="h-4 w-4" />
              <span>{label}</span>
            </button>
          );
        })}
      </nav>

      {/* Ctrl+K Command Palette */}
      {cmdOpen && (
        <div
          className="fixed inset-0 z-50 flex items-start justify-center bg-black/55 pt-[14vh] p-4 backdrop-blur-[2px]"
          onClick={() => setCmdOpen(false)}
        >
          <div
            className="w-full max-w-lg overflow-hidden rounded-[12px] border border-line bg-surface shadow-[0_20px_50px_rgba(0,0,0,0.5)]"
            onClick={(e) => e.stopPropagation()}
          >
            <div className="flex items-center border-b border-line px-4">
              <Search className="h-4 w-4 text-fg-muted" />
              <input
                autoFocus
                value={cmdQuery}
                onChange={(e) => setCmdQuery(e.target.value)}
                placeholder="Jump to page, resource, project, or action…"
                className="h-12 flex-1 bg-transparent px-3 text-[13.5px] text-fg placeholder:text-fg-faint outline-none"
              />
              <Kbd>Esc</Kbd>
            </div>
            <div className="max-h-80 overflow-y-auto p-1.5">
              {cmdMatches.map((m) => {
                const Icon = m.icon;
                return (
                  <button
                    key={m.id}
                    type="button"
                    onClick={() => jump(m.id)}
                    className="flex w-full items-center justify-between rounded-[6px] px-3 py-2 text-[13px] text-fg hover:bg-surface-hover"
                  >
                    <span className="flex items-center gap-2.5">
                      <Icon className="h-4 w-4 text-fg-muted" />
                      {m.label}
                    </span>
                    <span className="font-mono text-[10.5px] text-fg-muted">{m.group}</span>
                  </button>
                );
              })}
              {!cmdQuery.trim() && (
                <>
                  <div className="mt-1.5 border-t border-line px-3 pt-2 pb-1 font-mono text-[10px] uppercase tracking-[0.06em] text-fg-faint">
                    Quick Actions
                  </div>
                  {[
                    {
                      label: pausedAll ? 'Resume all agent access' : 'Emergency pause all agents',
                      hint: 'Control',
                      run: () => {
                        setCmdOpen(false);
                        void togglePauseAll();
                      },
                    },
                    { label: 'Deploy new project', hint: 'Projects', run: () => jump('deploys') },
                    { label: 'Pair an AI agent', hint: 'Agents', run: () => jump('agents') },
                    { label: 'Inspect recovery snapshots', hint: 'Recovery', run: () => jump('recovery') },
                    { label: 'Open web terminal', hint: 'Shell', run: () => jump('terminal') },
                    {
                      label: darkMode ? 'Switch to light mode' : 'Switch to dark mode',
                      hint: 'Theme',
                      run: () => {
                        setDarkMode((v) => !v);
                        setCmdOpen(false);
                      },
                    },
                    {
                      label: 'Keyboard shortcuts',
                      hint: '?',
                      run: () => {
                        setCmdOpen(false);
                        setShortcutsOpen(true);
                      },
                    },
                  ].map((qa) => (
                    <button
                      key={qa.label}
                      type="button"
                      onClick={qa.run}
                      className="flex w-full items-center justify-between rounded-[6px] px-3 py-1.5 text-[12.5px] text-fg-secondary hover:bg-surface-hover hover:text-fg"
                    >
                      <span>{qa.label}</span>
                      <span className="font-mono text-[10.5px] text-fg-muted">{qa.hint}</span>
                    </button>
                  ))}
                </>
              )}
              {searchHits.length > 0 && (
                <>
                  <div className="mt-1.5 border-t border-line px-3 pt-2 pb-1 font-mono text-[10px] uppercase tracking-[0.06em] text-fg-faint">
                    Resources
                  </div>
                  {searchHits.map((h, i) => (
                    <button
                      key={`${h.kind}-${h.label}-${i}`}
                      type="button"
                      onClick={() => jump(h.page)}
                      className="flex w-full items-center justify-between gap-2 rounded-[6px] px-3 py-2 text-left text-[13px] text-fg hover:bg-surface-hover"
                    >
                      <span className="min-w-0 truncate">
                        <span className="font-medium">{h.label}</span>
                        {h.detail && <span className="ml-2 text-[11.5px] text-fg-muted">{h.detail}</span>}
                      </span>
                      <span className="shrink-0 font-mono text-[11px] text-fg-muted">{h.kind}</span>
                    </button>
                  ))}
                </>
              )}
            </div>
          </div>
        </div>
      )}

      {shortcutsOpen && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center bg-black/55 p-4 backdrop-blur-[2px]"
          onClick={() => setShortcutsOpen(false)}
        >
          <div
            className="w-full max-w-sm overflow-hidden rounded-[12px] border border-line bg-surface shadow-[0_20px_50px_rgba(0,0,0,0.5)]"
            onClick={(e) => e.stopPropagation()}
          >
            <div className="flex items-center justify-between border-b border-line px-4 py-3">
              <span className="text-[14px] font-semibold text-fg">Keyboard Shortcuts</span>
              <button
                type="button"
                onClick={() => setShortcutsOpen(false)}
                aria-label="Close shortcuts"
                className="rounded p-1 text-fg-muted hover:bg-surface-hover hover:text-fg"
              >
                <X className="h-4 w-4" />
              </button>
            </div>
            <div className="divide-y divide-line px-4 py-1 text-[13px]">
              {[
                ['Ctrl / ⌘ + K', 'Command palette & global search'],
                ['?', 'Toggle this shortcut guide'],
                ['Ctrl + S', 'Save file inside editor'],
                ['Esc', 'Close modal or minimize approval dialog'],
              ].map(([k, desc]) => (
                <div key={k} className="flex items-center justify-between gap-3 py-2.5">
                  <span className="text-fg-secondary">{desc}</span>
                  <Kbd>{k}</Kbd>
                </div>
              ))}
            </div>
          </div>
        </div>
      )}

      {updateOpen && versionInfo && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center bg-black/55 p-4 backdrop-blur-[2px]"
          onClick={() => setUpdateOpen(false)}
        >
          <div
            className="w-full max-w-lg overflow-hidden rounded-[12px] border border-line bg-surface shadow-[0_20px_50px_rgba(0,0,0,0.5)]"
            onClick={(e) => e.stopPropagation()}
          >
            <div className="flex items-center justify-between border-b border-line px-5 py-3.5">
              <span className="text-[14.5px] font-semibold text-fg">Update available: {versionInfo.latest}</span>
              <button
                type="button"
                onClick={() => setUpdateOpen(false)}
                aria-label="Close update dialog"
                className="rounded p-1 text-fg-muted hover:bg-surface-hover hover:text-fg"
              >
                <X className="h-4 w-4" />
              </button>
            </div>
            <div className="space-y-3 p-5 text-[13px]">
              <div className="font-mono text-[12px] text-fg-muted">
                Current: v{versionInfo.current} → Latest: {versionInfo.latest}
              </div>
              {versionInfo.notes && (
                <pre className="max-h-56 overflow-auto whitespace-pre-wrap rounded-[8px] border border-line bg-surface-muted p-3 font-mono text-[11.5px] text-fg-secondary">
                  {versionInfo.notes}
                </pre>
              )}
              <div className="flex items-center justify-end gap-2 pt-2">
                <a
                  href={versionInfo.release_url}
                  target="_blank"
                  rel="noreferrer"
                  className="inline-flex h-8 items-center gap-1.5 rounded-[6px] bg-primary px-3 text-[13px] font-medium text-primary-fg hover:opacity-90"
                >
                  View Release <ExternalLink className="h-3.5 w-3.5" />
                </a>
              </div>
            </div>
          </div>
        </div>
      )}

      {/* Global one-at-a-time approval dialog; the Agents page owns the full panel. */}
      <GlobalApprovalModal
        approvals={approvalNotifications.approvals}
        refresh={approvalNotifications.refresh}
        onToast={toast}
        hidden={page === 'agents'}
        onOpenAgents={() => jump('agents')}
      />

      <ToastStack items={toasts} />
    </div>
  );
}
