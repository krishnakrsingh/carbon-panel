import React, { useState } from 'react';
import {
  ArrowLeft,
  ArrowRight,
  Check,
  CheckCircle2,
  ChevronDown,
  Copy,
  Eye,
  EyeOff,
  Globe,
  Loader2,
  Lock,
  Moon,
  Server,
  Sun,
  Terminal,
} from 'lucide-react';

interface CommonProps {
  darkMode: boolean;
  onToggleDark: () => void;
}

export interface SetupCompletion {
  username: string;
  restartRequired: boolean;
}

interface SetupScreenProps extends CommonProps {
  setupUser: string;
  setSetupUser: (v: string) => void;
  setupPass: string;
  setSetupPass: (v: string) => void;
  setupPass2: string;
  setSetupPass2: (v: string) => void;
  setupBind: string;
  setSetupBind: (v: string) => void;
  setupToken: string;
  setSetupToken: (v: string) => void;
  setupTokenRequired: boolean;
  setupMode: 'direct' | 'tunnel';
  setSetupMode: (v: 'direct' | 'tunnel') => void;
  setupCfEnabled: boolean;
  setSetupCfEnabled: (v: boolean) => void;
  setupErr: string;
  setSetupErr: (v: string) => void;
  setupBusy: boolean;
  setupComplete: SetupCompletion | null;
  onSubmit: (e: React.FormEvent) => void;
  onEnterDashboard: () => void;
}

interface LoginScreenProps extends CommonProps {
  loginUser: string;
  setLoginUser: (v: string) => void;
  loginPass: string;
  setLoginPass: (v: string) => void;
  loginTotp: string;
  setLoginTotp: (v: string) => void;
  needTotp: boolean;
  loginErr: string;
  loginBusy: boolean;
  onSubmit: (e: React.FormEvent) => void;
}

function AuthShell({
  badge,
  headline,
  subcopy,
  darkMode,
  onToggleDark,
  children,
}: {
  badge: string;
  headline: string;
  subcopy: string;
  darkMode: boolean;
  onToggleDark: () => void;
  children: React.ReactNode;
}) {
  return (
    <div className="relative flex min-h-screen items-center justify-center bg-[#fafafa] p-4 sm:p-6">
      <div className="carbon-dots pointer-events-none absolute inset-0 opacity-60" />

      <div className="relative z-10 grid w-full max-w-[960px] grid-cols-1 overflow-hidden rounded-[20px] border border-[#ebebeb] bg-white shadow-[0_24px_64px_-20px_rgba(0,0,0,0.12)] md:grid-cols-[380px_1fr]">
        {/* Left flat matte brand panel */}
        <div className="flex flex-col justify-between bg-[#111111] p-8 text-white sm:p-10">
          <div>
            <div className="flex items-center justify-between">
              <div className="flex items-center gap-2.5">
                <img
                  src="/logo.jpg"
                  alt="Carbon"
                  className="h-7 w-7 rounded-[6px] object-cover"
                />
                <span className="text-[14px] font-semibold tracking-[-0.015em] text-white">
                  Carbon
                </span>
              </div>
              <span className="font-mono text-[10.5px] uppercase tracking-[0.08em] text-[#71717a]">
                {badge}
              </span>
            </div>

            <div className="mt-12 md:mt-16">
              <h2 className="text-[28px] font-semibold leading-[1.12] tracking-[-0.035em] text-white">
                {headline}
              </h2>
              <p className="mt-3.5 text-[13.5px] leading-[1.6] text-[#a1a1aa]">
                {subcopy}
              </p>
            </div>

            <div className="mt-10 hidden md:block">
              <dl className="divide-y divide-white/[0.08] border-y border-white/[0.08] text-[12.5px]">
                <div className="flex items-center justify-between gap-4 py-2.5">
                  <dt className="font-mono text-[11px] uppercase tracking-[0.06em] text-[#71717a]">Stack</dt>
                  <dd className="text-[#e4e4e7]">Docker, Nginx, 16 DB engines</dd>
                </div>
                <div className="flex items-center justify-between gap-4 py-2.5">
                  <dt className="font-mono text-[11px] uppercase tracking-[0.06em] text-[#71717a]">Security</dt>
                  <dd className="text-[#e4e4e7]">Argon2id, 2FA, WAF, iptables</dd>
                </div>
                <div className="flex items-center justify-between gap-4 py-2.5">
                  <dt className="font-mono text-[11px] uppercase tracking-[0.06em] text-[#71717a]">Agents</dt>
                  <dd className="text-[#e4e4e7]">104 MCP tools at /mcp</dd>
                </div>
              </dl>

              <div className="mt-6">
                <div className="mb-3 font-mono text-[10px] uppercase tracking-[0.08em] text-[#71717a]">
                  Works with
                </div>
                <div className="flex items-center gap-4">
                  {STACK_LOGOS.map((logo) => (
                    <img
                      key={logo.alt}
                      src={logo.src}
                      alt={logo.alt}
                      title={logo.alt}
                      className={`h-[18px] w-[18px] object-contain opacity-85 transition-opacity hover:opacity-100 ${
                        logo.invert ? 'brightness-0 invert' : ''
                      }`}
                    />
                  ))}
                </div>
              </div>
            </div>
          </div>

          <div className="mt-10 flex items-center justify-between pt-4 font-mono text-[11px] text-[#71717a]">
            <span>Carbon Panel v2.0</span>
            <button
              type="button"
              onClick={onToggleDark}
              title={darkMode ? 'Switch to light mode' : 'Switch to dark mode'}
              className="inline-flex h-7 w-7 items-center justify-center rounded-[6px] text-[#a1a1aa] transition-colors hover:bg-white/[0.08] hover:text-white"
            >
              {darkMode ? <Sun className="h-3.5 w-3.5" /> : <Moon className="h-3.5 w-3.5" />}
            </button>
          </div>
        </div>

        {/* Right form panel */}
        <div className="flex flex-col justify-center p-7 sm:p-10 md:px-12 md:py-10">
          {children}
        </div>
      </div>
    </div>
  );
}

const INPUT_CLS =
  'h-10 w-full rounded-[8px] border border-[#e5e5e5] bg-white px-3 text-[13.5px] text-[#171717] placeholder:text-[#a1a1aa] outline-none transition-all focus:border-[#171717] focus:ring-3 focus:ring-black/5 dark:focus:border-white/40 dark:focus:ring-white/10';

const TOKEN_CMD = "sudo journalctl -u carbon | grep 'setup token'";
const RESTART_CMD = 'sudo systemctl restart carbon';

function CloudflareLogo({ className = 'h-4 w-4' }: { className?: string }) {
  return (
    <svg viewBox="0 0 24 24" className={className} aria-hidden="true">
      <path
        fill="#F38020"
        d="M16.509 16.557a1.69 1.69 0 0 0-.143-.657 1.37 1.37 0 0 0-.372-.482 1.24 1.24 0 0 0-.553-.268l-6.112-.073c-.117 0-.213-.052-.268-.138a.32.32 0 0 1-.027-.298.42.42 0 0 1 .18-.202.35.35 0 0 1 .206-.058l6.165-.074a2.84 2.84 0 0 0 1.482-.482 2.48 2.48 0 0 0 .887-1.158l.355-.927a.46.46 0 0 0 .024-.226C17.89 9.79 16.21 8.48 14.2 8.48c-1.855 0-3.443 1.124-4.017 2.756a1.9 1.9 0 0 0-1.3-.363 1.92 1.92 0 0 0-1.69 1.678c-.02.183-.01.367.028.546A2.68 2.68 0 0 0 4.6 15.77c0 .23.03.46.09.68a.31.31 0 0 0 .3.232h11.21a.32.32 0 0 0 .309-.125z"
      />
      <path
        fill="#FAAE40"
        d="M19.04 11.49a3.4 3.4 0 0 0-.353.02.27.27 0 0 0-.227.193l-.244.843c-.106.364-.067.702.11.95.16.228.43.362.757.377l1.318.08a.29.29 0 0 1 .222.113.31.31 0 0 1 .032.256.4.4 0 0 1-.165.215.35.35 0 0 1-.19.062l-1.37.08c-.743.034-1.54.636-1.82 1.365l-.099.257a.2.2 0 0 0 .048.203.21.21 0 0 0 .145.064h4.71a.3.3 0 0 0 .29-.218 3.16 3.16 0 0 0-3.184-4.86z"
      />
    </svg>
  );
}

const STACK_LOGOS: { src: string; alt: string; invert?: boolean }[] = [
  { src: '/logos/docker.svg', alt: 'Docker' },
  { src: '/logos/nginx.svg', alt: 'Nginx' },
  { src: '/logos/postgresql.svg', alt: 'PostgreSQL' },
  { src: '/logos/mcp.svg', alt: 'MCP', invert: true },
  { src: '/logos/claude.svg', alt: 'Claude' },
  { src: '/logos/cursor.svg', alt: 'Cursor', invert: true },
  { src: '/logos/vscode.svg', alt: 'VS Code' },
];

function CopyCommand({ command }: { command: string }) {
  const [copied, setCopied] = useState(false);

  const handleCopy = () => {
    navigator.clipboard?.writeText(command).then(() => {
      setCopied(true);
      setTimeout(() => setCopied(false), 1800);
    }).catch(() => {});
  };

  return (
    <div className="mt-1.5 flex items-center justify-between gap-2 rounded-[7px] border border-[#ebebeb] bg-[#fafafa] px-2.5 py-1.5 font-mono text-[11px] text-[#666]">
      <div className="flex min-w-0 items-center gap-1.5">
        <Terminal className="h-3 w-3 shrink-0 text-[#8f8f8f]" />
        <span className="truncate">{command}</span>
      </div>
      <button
        type="button"
        onClick={handleCopy}
        className="inline-flex shrink-0 items-center gap-1 rounded-[5px] px-1.5 py-0.5 text-[10.5px] font-medium text-[#4d4d4d] transition-colors hover:bg-[#ebebeb] hover:text-[#171717]"
        title="Copy command"
      >
        {copied ? (
          <>
            <Check className="h-3 w-3 text-emerald-600" />
            <span className="text-emerald-600">Copied</span>
          </>
        ) : (
          <>
            <Copy className="h-3 w-3" />
            <span>Copy</span>
          </>
        )}
      </button>
    </div>
  );
}

export function SetupScreen({
  darkMode,
  onToggleDark,
  setupUser,
  setSetupUser,
  setupPass,
  setSetupPass,
  setupPass2,
  setSetupPass2,
  setupBind,
  setSetupBind,
  setupToken,
  setSetupToken,
  setupTokenRequired,
  setupMode,
  setSetupMode,
  setupCfEnabled,
  setSetupCfEnabled,
  setupErr,
  setSetupErr,
  setupBusy,
  setupComplete,
  onSubmit,
  onEnterDashboard,
}: SetupScreenProps) {
  const [step, setStep] = useState<1 | 2>(1);
  const [showPass, setShowPass] = useState(false);
  const [showAdvanced, setShowAdvanced] = useState(false);

  const passOk = setupPass.length >= 12;
  const passMatch = setupPass.length > 0 && setupPass === setupPass2;
  const isTunnel = setupMode === 'tunnel';
  const modeLabel = isTunnel ? 'Homelab' : 'Public VPS';

  const brandBadge = setupComplete
    ? 'Ready'
    : isTunnel
      ? 'Homelab'
      : 'Public VPS';

  const brandHeadline = setupComplete
    ? 'Your panel is ready.'
    : isTunnel
      ? 'Homelab setup, zero open ports.'
      : 'Production setup for your VPS.';

  const brandSubcopy = setupComplete
    ? 'Admin access is locked in. Review your summary and jump into the dashboard.'
    : isTunnel
      ? 'Carbon enables Cloudflare Tunnel automatically so you can reach your home server safely from anywhere.'
      : 'Carbon configures Nginx and Let\'s Encrypt HTTPS for your public IP. You can also add Cloudflare Tunnel anytime.';

  const handleFormSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    if (step === 1) {
      setSetupErr('');
      setStep(2);
      return;
    }
    onSubmit(e);
  };

  if (setupComplete) {
    return (
      <AuthShell
        badge={brandBadge}
        headline={brandHeadline}
        subcopy={brandSubcopy}
        darkMode={darkMode}
        onToggleDark={onToggleDark}
      >
        <div className="w-full max-w-[440px] self-center">
          <div className="mb-4 flex h-10 w-10 items-center justify-center rounded-full bg-emerald-50 text-emerald-600 dark:bg-emerald-950/60 dark:text-emerald-400">
            <CheckCircle2 className="h-5 w-5" />
          </div>
          <h1 className="text-[22px] font-semibold tracking-[-0.025em] text-[#171717]">
            You&apos;re all set
          </h1>
          <p className="mt-1 text-[13px] text-[#8f8f8f]">
            First-run setup is now permanently closed. Here&apos;s your configuration:
          </p>

          <div className="mt-5 divide-y divide-[#ebebeb] rounded-[10px] border border-[#ebebeb] bg-[#fafafa] text-[13px]">
            <div className="flex items-center justify-between px-3.5 py-2.5">
              <span className="text-[#8f8f8f]">Admin user</span>
              <span className="font-medium text-[#171717]">{setupComplete.username}</span>
            </div>
            <div className="flex items-center justify-between px-3.5 py-2.5">
              <span className="text-[#8f8f8f]">Environment</span>
              <span className="font-medium text-[#171717]">
                {modeLabel}
                {isTunnel ? ' (Cloudflare Tunnel)' : setupCfEnabled ? ' + Tunnel' : ' (Nginx + HTTPS)'}
              </span>
            </div>
            <div className="flex items-center justify-between px-3.5 py-2.5">
              <span className="text-[#8f8f8f]">Listen address</span>
              <span className="font-mono text-[12px] text-[#171717]">{setupBind}</span>
            </div>
          </div>

          {setupComplete.restartRequired && (
            <div className="mt-4">
              <span className="block text-[12px] font-medium text-[#4d4d4d]">
                Restart the service to apply the listen address:
              </span>
              <CopyCommand command={RESTART_CMD} />
            </div>
          )}

          <button
            type="button"
            onClick={onEnterDashboard}
            className="mt-6 flex h-10 w-full items-center justify-center gap-2 rounded-[8px] bg-[#171717] text-[13.5px] font-medium text-white transition-colors hover:bg-[#2b2b2b]"
          >
            <span>Open Dashboard</span>
            <ArrowRight className="h-4 w-4" />
          </button>
        </div>
      </AuthShell>
    );
  }

  return (
    <AuthShell
      badge={brandBadge}
      headline={brandHeadline}
      subcopy={brandSubcopy}
      darkMode={darkMode}
      onToggleDark={onToggleDark}
    >
      <form onSubmit={handleFormSubmit} className="w-full max-w-[440px] self-center">
        {/* Stepper */}
        <div className="mb-6 flex items-center gap-3">
          <button
            type="button"
            onClick={() => { setSetupErr(''); setStep(1); }}
            className="flex items-center gap-2 text-[12px] font-medium"
          >
            <span
              className={`flex h-5 w-5 items-center justify-center rounded-full text-[11px] font-semibold transition-colors ${
                step === 2
                  ? 'bg-[#0070f3] text-white'
                  : 'bg-[#171717] text-white'
              }`}
            >
              {step === 2 ? <Check className="h-3 w-3" /> : '1'}
            </span>
            <span className={step === 1 ? 'text-[#171717]' : 'text-[#8f8f8f]'}>
              Environment
            </span>
          </button>
          <div className="h-px flex-1 bg-[#ebebeb]">
            <div
              className={`h-full bg-[#171717] transition-all duration-300 ${
                step === 2 ? 'w-full' : 'w-0'
              }`}
            />
          </div>
          <button
            type="button"
            onClick={() => { setSetupErr(''); setStep(2); }}
            className="flex items-center gap-2 text-[12px] font-medium"
          >
            <span
              className={`flex h-5 w-5 items-center justify-center rounded-full text-[11px] font-semibold transition-colors ${
                step === 2
                  ? 'bg-[#171717] text-white'
                  : 'border border-[#d4d4d4] text-[#8f8f8f]'
              }`}
            >
              2
            </span>
            <span className={step === 2 ? 'text-[#171717]' : 'text-[#8f8f8f]'}>
              Account
            </span>
          </button>
        </div>

        {step === 1 ? (
          <div>
            <h1 className="text-[22px] font-semibold tracking-[-0.025em] text-[#171717]">
              Where is this server?
            </h1>
            <p className="mt-1 text-[13px] text-[#8f8f8f]">
              Choose your setup profile. You can change this anytime in Settings.
            </p>

            <div className="mt-5 grid grid-cols-1 gap-2.5 sm:grid-cols-2">
              <button
                type="button"
                onClick={() => setSetupMode('direct')}
                className={`flex flex-col rounded-[12px] border p-4 text-left transition-all ${
                  setupMode === 'direct'
                    ? 'border-[#171717] bg-[#f7f7f7] ring-1 ring-[#171717]'
                    : 'border-[#ebebeb] hover:border-[#d4d4d4] hover:bg-[#fafafa]'
                }`}
              >
                <div className="mb-3 flex items-center justify-between">
                  <div className="flex h-9 w-9 items-center justify-center rounded-[9px] border border-[#ebebeb] bg-white shadow-[0_1px_2px_rgba(0,0,0,0.04)]">
                    <img src="/logos/nginx.svg" alt="Nginx" className="h-5 w-5" />
                  </div>
                  <span
                    className={`rounded-full px-2 py-0.5 text-[10px] font-medium ${
                      setupMode === 'direct'
                        ? 'bg-[#171717] text-white'
                        : 'bg-[#f2f2f2] text-[#666]'
                    }`}
                  >
                    Recommended
                  </span>
                </div>
                <span className="text-[13.5px] font-semibold text-[#171717]">Public VPS</span>
                <span className="mt-1 text-[11.5px] leading-snug text-[#8f8f8f]">
                  Cloud VM with a public IP. Uses Nginx &amp; free Let&apos;s Encrypt HTTPS.
                </span>
                <div className="mt-3 flex items-center gap-1.5 border-t border-[#ebebeb]/80 pt-2.5">
                  <span className="inline-flex items-center gap-1 rounded-[5px] bg-emerald-50 px-1.5 py-0.5 text-[10px] font-medium text-emerald-700 dark:bg-emerald-950/60 dark:text-emerald-300">
                    <img src="/logos/nginx.svg" alt="" className="h-2.5 w-2.5" />
                    Nginx
                  </span>
                  <span className="inline-flex items-center gap-1 rounded-[5px] bg-sky-50 px-1.5 py-0.5 text-[10px] font-medium text-sky-700 dark:bg-sky-950/60 dark:text-sky-300">
                    <Lock className="h-2.5 w-2.5" />
                    Let&apos;s Encrypt
                  </span>
                </div>
              </button>

              <button
                type="button"
                onClick={() => { setSetupMode('tunnel'); setSetupCfEnabled(true); }}
                className={`flex flex-col rounded-[12px] border p-4 text-left transition-all ${
                  setupMode === 'tunnel'
                    ? 'border-[#171717] bg-[#f7f7f7] ring-1 ring-[#171717]'
                    : 'border-[#ebebeb] hover:border-[#d4d4d4] hover:bg-[#fafafa]'
                }`}
              >
                <div className="mb-3 flex items-center justify-between">
                  <div className="flex h-9 w-9 items-center justify-center rounded-[9px] border border-[#ebebeb] bg-white shadow-[0_1px_2px_rgba(0,0,0,0.04)]">
                    <CloudflareLogo className="h-5 w-5" />
                  </div>
                  {setupMode === 'tunnel' && (
                    <span className="rounded-full bg-[#171717] px-2 py-0.5 text-[10px] font-medium text-white">
                      Selected
                    </span>
                  )}
                </div>
                <span className="text-[13.5px] font-semibold text-[#171717]">Homelab / Behind NAT</span>
                <span className="mt-1 text-[11.5px] leading-snug text-[#8f8f8f]">
                  Home PC, Pi, or LAN box. Uses free Cloudflare Tunnel with no open ports.
                </span>
                <div className="mt-3 flex items-center gap-1.5 border-t border-[#ebebeb]/80 pt-2.5">
                  <span className="inline-flex items-center gap-1 rounded-[5px] bg-orange-50 px-1.5 py-0.5 text-[10px] font-medium text-orange-700 dark:bg-orange-950/50 dark:text-orange-300">
                    <CloudflareLogo className="h-2.5 w-2.5" />
                    Cloudflare Tunnel
                  </span>
                </div>
              </button>
            </div>

            {setupMode === 'direct' ? (
              <label className="mt-3.5 flex cursor-pointer items-center gap-2.5 rounded-[8px] border border-[#ebebeb] bg-[#fafafa] px-3 py-2.5 text-[12px] text-[#4d4d4d]">
                <input
                  type="checkbox"
                  checked={setupCfEnabled}
                  onChange={(e) => setSetupCfEnabled(e.target.checked)}
                  className="accent-[#171717]"
                />
                <CloudflareLogo className="h-4 w-4 shrink-0" />
                <span>Also enable Cloudflare Tunnel alongside Nginx</span>
              </label>
            ) : (
              <div className="mt-3.5 flex items-center gap-2.5 rounded-[8px] border border-[#fed7aa] bg-[#fff7ed] px-3 py-2.5 text-[12px] text-[#9a3412] dark:border-[#7c2d12] dark:bg-[#431407]/50 dark:text-[#fdba74]">
                <CloudflareLogo className="h-4 w-4 shrink-0" />
                <span>Cloudflare Tunnel will be enabled automatically — no port forwarding needed.</span>
              </div>
            )}

            {/* Collapsible advanced listen address */}
            <div className="mt-3.5">
              <button
                type="button"
                onClick={() => setShowAdvanced((v) => !v)}
                className="flex items-center gap-1.5 text-[12px] font-medium text-[#666] transition-colors hover:text-[#171717]"
              >
                <ChevronDown
                  className={`h-3.5 w-3.5 transition-transform ${showAdvanced ? 'rotate-180' : ''}`}
                />
                <span>Advanced network settings</span>
                {!showAdvanced && (
                  <span className="ml-1 font-mono text-[10.5px] text-[#a1a1aa]">
                    ({setupBind})
                  </span>
                )}
              </button>

              {showAdvanced && (
                <label className="mt-2.5 block">
                  <span className="mb-1.5 block text-[11.5px] font-medium text-[#4d4d4d]">
                    Listen address <span className="font-normal text-[#8f8f8f]">(applies on restart)</span>
                  </span>
                  <select
                    value={setupBind}
                    onChange={(e) => setSetupBind(e.target.value)}
                    className={INPUT_CLS}
                  >
                    <option value="127.0.0.1:18080">127.0.0.1:18080 — Loopback only (recommended)</option>
                    <option value="0.0.0.0:18080">0.0.0.0:18080 — All interfaces (trusted LAN only)</option>
                  </select>
                </label>
              )}
            </div>

            <button
              type="button"
              onClick={() => { setSetupErr(''); setStep(2); }}
              className="mt-6 flex h-10 w-full items-center justify-center gap-2 rounded-[8px] bg-[#171717] text-[13.5px] font-medium text-white transition-colors hover:bg-[#2b2b2b]"
            >
              <span>Continue</span>
              <ArrowRight className="h-4 w-4" />
            </button>
          </div>
        ) : (
          <div>
            {/* Chosen environment summary pill */}
            <div className="mb-3 flex items-center justify-between rounded-[8px] border border-[#ebebeb] bg-[#fafafa] px-3 py-1.5 text-[12px]">
              <div className="flex items-center gap-2 text-[#4d4d4d]">
                {isTunnel ? <Server className="h-3.5 w-3.5" /> : <Globe className="h-3.5 w-3.5" />}
                <span className="font-medium text-[#171717]">{modeLabel}</span>
                <span className="text-[#a1a1aa]">·</span>
                <span className="font-mono text-[11px] text-[#8f8f8f]">{setupBind}</span>
              </div>
              <button
                type="button"
                onClick={() => { setSetupErr(''); setStep(1); }}
                className="text-[11.5px] font-medium text-[#0070f3] hover:underline"
              >
                Change
              </button>
            </div>

            <h1 className="text-[22px] font-semibold tracking-[-0.025em] text-[#171717]">
              Create admin account
            </h1>
            <p className="mt-1 text-[13px] text-[#8f8f8f]">
              Setup mode locks permanently once this account is created.
            </p>

            {setupErr && (
              <div className="mt-4 rounded-[8px] border border-[#fbd5d5] bg-[#fff5f5] px-3 py-2 text-[12.5px] text-[#c50000]">
                {setupErr}
              </div>
            )}

            <div className="mt-4 space-y-3.5">
              <label className="block">
                <span className="mb-1.5 block text-[12px] font-medium text-[#4d4d4d]">
                  Username
                </span>
                <input
                  value={setupUser}
                  onChange={(e) => setSetupUser(e.target.value)}
                  required
                  autoComplete="username"
                  placeholder="admin"
                  className={INPUT_CLS}
                />
              </label>

              <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                <label className="block">
                  <span className="mb-1.5 flex items-center justify-between text-[12px] font-medium text-[#4d4d4d]">
                    <span>Password</span>
                    <span className={`font-mono text-[10.5px] ${passOk ? 'text-[#0070f3]' : 'text-[#a1a1aa]'}`}>
                      {setupPass.length}/12+
                    </span>
                  </span>
                  <div className="relative">
                    <input
                      type={showPass ? 'text' : 'password'}
                      value={setupPass}
                      onChange={(e) => setSetupPass(e.target.value)}
                      required
                      minLength={12}
                      autoComplete="new-password"
                      placeholder="12+ characters"
                      className={`${INPUT_CLS} pr-9`}
                    />
                    <button
                      type="button"
                      tabIndex={-1}
                      onClick={() => setShowPass((v) => !v)}
                      className="absolute right-2.5 top-1/2 -translate-y-1/2 text-[#8f8f8f] hover:text-[#171717]"
                      aria-label={showPass ? 'Hide password' : 'Show password'}
                    >
                      {showPass ? <EyeOff className="h-4 w-4" /> : <Eye className="h-4 w-4" />}
                    </button>
                  </div>
                </label>

                <label className="block">
                  <span className="mb-1.5 flex items-center justify-between text-[12px] font-medium text-[#4d4d4d]">
                    <span>Confirm</span>
                    {setupPass2.length > 0 && (
                      <span className={`font-mono text-[10.5px] ${passMatch ? 'text-emerald-600' : 'text-[#c50000]'}`}>
                        {passMatch ? 'Match' : 'Mismatch'}
                      </span>
                    )}
                  </span>
                  <input
                    type={showPass ? 'text' : 'password'}
                    value={setupPass2}
                    onChange={(e) => setSetupPass2(e.target.value)}
                    required
                    minLength={12}
                    autoComplete="new-password"
                    placeholder="Repeat password"
                    className={INPUT_CLS}
                  />
                </label>
              </div>

              {setupTokenRequired && (
                <label className="block">
                  <span className="mb-1.5 block text-[12px] font-medium text-[#4d4d4d]">
                    One-time setup token
                  </span>
                  <input
                    value={setupToken}
                    onChange={(e) => setSetupToken(e.target.value)}
                    required
                    autoComplete="off"
                    placeholder="Paste setup token"
                    className={`${INPUT_CLS} font-mono text-[12.5px]`}
                  />
                  <CopyCommand command={TOKEN_CMD} />
                </label>
              )}
            </div>

            <div className="mt-5 flex items-center gap-2.5">
              <button
                type="button"
                onClick={() => { setSetupErr(''); setStep(1); }}
                className="flex h-10 items-center justify-center gap-1.5 rounded-[8px] border border-[#ebebeb] px-4 text-[13px] font-medium text-[#4d4d4d] transition-colors hover:bg-[#fafafa]"
              >
                <ArrowLeft className="h-3.5 w-3.5" />
                <span>Back</span>
              </button>
              <button
                type="submit"
                disabled={setupBusy}
                className="flex h-10 flex-1 items-center justify-center gap-2 rounded-[8px] bg-[#171717] text-[13.5px] font-medium text-white transition-colors hover:bg-[#2b2b2b] disabled:opacity-50"
              >
                {setupBusy ? (
                  <>
                    <Loader2 className="h-4 w-4 animate-spin" />
                    <span>Creating…</span>
                  </>
                ) : (
                  <>
                    <Lock className="h-3.5 w-3.5" />
                    <span>Create admin account</span>
                  </>
                )}
              </button>
            </div>
          </div>
        )}
      </form>
    </AuthShell>
  );
}

export function LoginScreen({
  darkMode,
  onToggleDark,
  loginUser,
  setLoginUser,
  loginPass,
  setLoginPass,
  loginTotp,
  setLoginTotp,
  needTotp,
  loginErr,
  loginBusy,
  onSubmit,
}: LoginScreenProps) {
  const [showPass, setShowPass] = useState(false);

  return (
    <AuthShell
      badge="Control Plane"
      headline="Every service, container, and log in one place."
      subcopy="Sign in to manage containers, databases, domains, security, backups, and MCP agents on this host."
      darkMode={darkMode}
      onToggleDark={onToggleDark}
    >
      <form onSubmit={onSubmit} className="w-full max-w-[360px] self-center">
        <div className="mb-1.5 font-mono text-[11px] font-medium uppercase tracking-[0.08em] text-[#8f8f8f]">
          {needTotp ? 'Two-Factor Check' : 'Sign In'}
        </div>
        <h1 className="text-[24px] font-semibold tracking-[-0.025em] text-[#171717]">
          {needTotp ? 'Verify your identity' : 'Welcome back'}
        </h1>
        <p className="mt-1 text-[13px] text-[#8f8f8f]">
          {needTotp
            ? 'Enter the 6-digit code from your authenticator app or a recovery code.'
            : 'Authenticate to continue to Carbon Panel.'}
        </p>

        {loginErr && (
          <div className="mt-4 rounded-[8px] border border-[#fbd5d5] bg-[#fff5f5] px-3 py-2 text-[12.5px] text-[#c50000]">
            {loginErr}
          </div>
        )}

        <div className="mt-6 space-y-4">
          <label className="block">
            <span className="mb-1.5 block text-[12px] font-medium text-[#4d4d4d]">
              Username
            </span>
            <input
              value={loginUser}
              onChange={(e) => setLoginUser(e.target.value)}
              required
              autoComplete="username"
              placeholder="Enter username"
              className={INPUT_CLS}
            />
          </label>

          <label className="block">
            <span className="mb-1.5 block text-[12px] font-medium text-[#4d4d4d]">
              Password
            </span>
            <div className="relative">
              <input
                type={showPass ? 'text' : 'password'}
                value={loginPass}
                onChange={(e) => setLoginPass(e.target.value)}
                required
                autoComplete="current-password"
                placeholder="Enter password"
                className={`${INPUT_CLS} pr-9`}
              />
              <button
                type="button"
                tabIndex={-1}
                onClick={() => setShowPass((v) => !v)}
                className="absolute right-2.5 top-1/2 -translate-y-1/2 text-[#8f8f8f] hover:text-[#171717]"
                aria-label={showPass ? 'Hide password' : 'Show password'}
              >
                {showPass ? <EyeOff className="h-4 w-4" /> : <Eye className="h-4 w-4" />}
              </button>
            </div>
          </label>

          {needTotp && (
            <label className="block">
              <span className="mb-1.5 block text-[12px] font-medium text-[#4d4d4d]">
                Authenticator code
              </span>
              <input
                value={loginTotp}
                onChange={(e) => setLoginTotp(e.target.value)}
                autoComplete="one-time-code"
                inputMode="text"
                placeholder="123456 or recovery code"
                className={`${INPUT_CLS} font-mono tracking-[0.06em]`}
                autoFocus
              />
            </label>
          )}
        </div>

        <button
          type="submit"
          disabled={loginBusy}
          className="mt-6 flex h-10 w-full items-center justify-center gap-2 rounded-[8px] bg-[#171717] text-[13.5px] font-medium text-white transition-colors hover:bg-[#2b2b2b] disabled:opacity-50"
        >
          {loginBusy ? (
            <>
              <Loader2 className="h-4 w-4 animate-spin" />
              <span>Signing in…</span>
            </>
          ) : (
            <span>Sign in</span>
          )}
        </button>

        <div className="mt-6 flex items-center justify-between border-t border-[#ebebeb] pt-4 text-[11.5px] text-[#8f8f8f]">
          <span className="font-mono">Carbon Panel</span>
          <span className="inline-flex items-center gap-1.5">
            <Lock className="h-3 w-3" />
            <span>Encrypted session</span>
          </span>
        </div>
      </form>
    </AuthShell>
  );
}
