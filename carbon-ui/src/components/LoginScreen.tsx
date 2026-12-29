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


import { AuthShell, INPUT_CLS, type LoginScreenProps } from './AuthShared';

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
