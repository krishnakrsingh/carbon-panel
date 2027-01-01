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


import { AuthShell, CloudflareLogo, CopyCommand, INPUT_CLS, RESTART_CMD, TOKEN_CMD, type SetupCompletion, type SetupScreenProps } from './AuthShared';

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
      ? 'For a home server behind NAT. After setup, connect a Cloudflare Tunnel from Settings to reach the panel with no open ports.'
      : 'For a VPS with a public IP. After setup, add a panel domain in Settings to enable Nginx and Let\'s Encrypt HTTPS.';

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
                  Cloud VM with a public IP. Add a panel domain in Settings after setup for Nginx &amp; Let&apos;s Encrypt HTTPS.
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
                  Home PC, Pi, or LAN box. Connect a Cloudflare Tunnel from Settings after setup — no open ports.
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
                <span>Plan to use Cloudflare Tunnel alongside Nginx (connect after setup)</span>
              </label>
            ) : (
              <div className="mt-3.5 flex items-center gap-2.5 rounded-[8px] border border-[#fed7aa] bg-[#fff7ed] px-3 py-2.5 text-[12px] text-[#9a3412] dark:border-[#7c2d12] dark:bg-[#431407]/50 dark:text-[#fdba74]">
                <CloudflareLogo className="h-4 w-4 shrink-0" />
                <span>Cloudflare Tunnel is connected from Settings after setup. Nothing is exposed during setup.</span>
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
                    <option value="0.0.0.0:18080">0.0.0.0:18080 - All interfaces (plain HTTP; trusted LAN only)</option>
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

