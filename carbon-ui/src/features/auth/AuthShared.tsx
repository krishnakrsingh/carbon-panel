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

export interface SetupScreenProps extends CommonProps {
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

export interface LoginScreenProps extends CommonProps {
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

export function AuthShell({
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

export const INPUT_CLS =
  'h-10 w-full rounded-[8px] border border-[#e5e5e5] bg-white px-3 text-[13.5px] text-[#171717] placeholder:text-[#a1a1aa] outline-none transition-all focus:border-[#171717] focus:ring-3 focus:ring-black/5 dark:focus:border-white/40 dark:focus:ring-white/10';

export const TOKEN_CMD = "sudo journalctl -u carbon | grep 'setup token'";
export const RESTART_CMD = 'sudo systemctl restart carbon';

export function CloudflareLogo({ className = 'h-4 w-4' }: { className?: string }) {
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

export function CopyCommand({ command }: { command: string }) {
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

