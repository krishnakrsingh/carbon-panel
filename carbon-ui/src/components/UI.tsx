import React, { useEffect } from 'react';
import { X } from 'lucide-react';
import type { ToastItem } from '../lib/api';

export function Button({
  variant = 'secondary',
  size = 'md',
  className = '',
  ...props
}: React.ButtonHTMLAttributes<HTMLButtonElement> & {
  variant?: 'primary' | 'secondary' | 'danger' | 'ghost';
  size?: 'sm' | 'md';
}) {
  const v = {
    primary: 'bg-[#171717] text-white border-[#171717] hover:bg-[#2b2b2b]',
    secondary: 'bg-white text-[#171717] border-[#ebebeb] hover:bg-[#f2f2f2] shadow-[0_1px_1px_rgba(0,0,0,0.03)]',
    danger: 'bg-white text-[#c50000] border-[#fbd5d5] hover:bg-[#fff5f5]',
    ghost: 'bg-transparent text-[#4d4d4d] border-transparent hover:bg-[#f2f2f2] hover:text-[#171717]',
  }[variant];
  const s = size === 'sm' ? 'h-7 px-2.5 text-xs' : 'h-8 px-3 text-[13px]';
  return (
    <button
      {...props}
      className={`inline-flex items-center justify-center gap-1.5 rounded-[6px] border font-medium transition-colors whitespace-nowrap disabled:opacity-50 ${v} ${s} ${className}`}
    />
  );
}

export function Badge({
  tone = 'neutral',
  children,
  className = '',
}: {
  tone?: 'neutral' | 'ok' | 'blue' | 'warn' | 'err';
  children: React.ReactNode;
  className?: string;
}) {
  const cls = {
    neutral: 'bg-[#f5f5f5] text-[#4d4d4d] border-[#ebebeb]',
    ok: 'bg-[#ecfdf5] text-[#065f46] border-[#a7f3d0]',
    blue: 'bg-[#f0f7ff] text-[#0761d1] border-[#d3e5ff]',
    warn: 'bg-[#fffbeb] text-[#92400e] border-[#fde68a]',
    err: 'bg-[#fff5f5] text-[#c50000] border-[#fbd5d5]',
  }[tone];
  return (
    <span className={`inline-flex items-center gap-1.5 rounded-full border px-2 py-0.5 text-[11px] font-medium whitespace-nowrap ${cls} ${className}`}>
      {children}
    </span>
  );
}

export function StatusDot({ active, warn }: { active?: boolean; warn?: boolean }) {
  const c = warn ? 'bg-[#f5a623]' : active ? 'bg-[#10b981]' : 'bg-[#a1a1a1]';
  return <span className={`inline-block h-1.5 w-1.5 shrink-0 rounded-full ${c}`} />;
}

export function PageHeader({
  title,
  subtitle,
  actions,
}: {
  title: string;
  subtitle?: string;
  actions?: React.ReactNode;
}) {
  return (
    <div className="mb-5 flex flex-wrap items-end justify-between gap-3 border-b border-[#ebebeb] pb-4">
      <div>
        <h1 className="text-[20px] font-semibold tracking-[-0.03em] text-[#171717] leading-tight">{title}</h1>
        {subtitle && <p className="mt-1 text-[13px] text-[#666666]">{subtitle}</p>}
      </div>
      {actions && <div className="flex flex-wrap items-center gap-2">{actions}</div>}
    </div>
  );
}

export function Panel({
  title,
  subtitle,
  actions,
  className = '',
  bodyClass = 'p-4',
  children,
}: {
  title?: React.ReactNode;
  subtitle?: string;
  actions?: React.ReactNode;
  className?: string;
  bodyClass?: string;
  children: React.ReactNode;
}) {
  return (
    <div className={`overflow-hidden rounded-[10px] border border-[#ebebeb] bg-white shadow-[0_1px_1px_rgba(0,0,0,0.03)] ${className}`}>
      {(title || actions) && (
        <div className="flex flex-wrap items-center justify-between gap-2 border-b border-[#ebebeb] px-4 py-2.5">
          <div>
            {title && <h3 className="text-[13px] font-semibold tracking-[-0.01em] text-[#171717]">{title}</h3>}
            {subtitle && <p className="text-[11.5px] text-[#8f8f8f]">{subtitle}</p>}
          </div>
          {actions && <div className="flex items-center gap-2">{actions}</div>}
        </div>
      )}
      <div className={bodyClass}>{children}</div>
    </div>
  );
}

export function Modal({
  open,
  title,
  onClose,
  wide = false,
  footer,
  children,
}: {
  open: boolean;
  title: string;
  onClose: () => void;
  wide?: boolean;
  footer?: React.ReactNode;
  children: React.ReactNode;
}) {
  useEffect(() => {
    if (!open) return;
    const h = (e: KeyboardEvent) => { if (e.key === 'Escape') onClose(); };
    window.addEventListener('keydown', h);
    return () => window.removeEventListener('keydown', h);
  }, [open, onClose]);

  if (!open) return null;
  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/35 p-4 backdrop-blur-[2px]" onClick={onClose}>
      <div
        className={`flex max-h-[88vh] w-full flex-col overflow-hidden rounded-[12px] border border-[#ebebeb] bg-white shadow-[0_8px_28px_rgba(0,0,0,0.14)] ${wide ? 'max-w-3xl' : 'max-w-xl'}`}
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center justify-between border-b border-[#ebebeb] px-5 py-3.5">
          <h3 className="text-[14.5px] font-semibold tracking-[-0.02em] text-[#171717]">{title}</h3>
          <button onClick={onClose} className="rounded-[6px] p-1 text-[#8f8f8f] hover:bg-[#f2f2f2] hover:text-[#171717]">
            <X className="h-4 w-4" />
          </button>
        </div>
        <div className="flex-1 overflow-y-auto p-5">{children}</div>
        {footer && <div className="flex items-center justify-end gap-2 border-t border-[#ebebeb] bg-[#fafafa] px-5 py-3">{footer}</div>}
      </div>
    </div>
  );
}

export function Drawer({
  open,
  title,
  subtitle,
  onClose,
  children,
}: {
  open: boolean;
  title: string;
  subtitle?: string;
  onClose: () => void;
  children: React.ReactNode;
}) {
  useEffect(() => {
    if (!open) return;
    const h = (e: KeyboardEvent) => { if (e.key === 'Escape') onClose(); };
    window.addEventListener('keydown', h);
    return () => window.removeEventListener('keydown', h);
  }, [open, onClose]);

  if (!open) return null;
  return (
    <div className="fixed inset-0 z-50 flex justify-end bg-black/25 backdrop-blur-[1px]" onClick={onClose}>
      <div
        className="flex h-full w-full max-w-2xl flex-col border-l border-[#ebebeb] bg-white shadow-[-8px_0_28px_rgba(0,0,0,0.08)]"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center justify-between border-b border-[#ebebeb] px-5 py-3.5">
          <div>
            <h3 className="text-[15px] font-semibold tracking-[-0.02em] text-[#171717]">{title}</h3>
            {subtitle && <p className="font-mono text-[11.5px] text-[#8f8f8f]">{subtitle}</p>}
          </div>
          <button onClick={onClose} className="rounded-[6px] p-1.5 text-[#8f8f8f] hover:bg-[#f2f2f2] hover:text-[#171717]">
            <X className="h-4 w-4" />
          </button>
        </div>
        <div className="flex-1 overflow-y-auto p-5">{children}</div>
      </div>
    </div>
  );
}

export function EmptyState({
  icon,
  title,
  desc,
  action,
}: {
  icon: React.ReactNode;
  title: string;
  desc: string;
  action?: React.ReactNode;
}) {
  return (
    <div className="flex flex-col items-center justify-center px-6 py-12 text-center">
      <div className="mb-3 flex h-10 w-10 items-center justify-center rounded-[10px] border border-[#ebebeb] bg-[#fafafa] text-[#8f8f8f]">
        {icon}
      </div>
      <div className="text-[13.5px] font-semibold text-[#171717]">{title}</div>
      <p className="mt-1 max-w-sm text-[12.5px] text-[#8f8f8f]">{desc}</p>
      {action && <div className="mt-4">{action}</div>}
    </div>
  );
}

export function ConfirmDialog({
  open,
  title,
  message,
  confirmLabel = 'Confirm',
  danger = true,
  onConfirm,
  onClose,
}: {
  open: boolean;
  title: string;
  message: string;
  confirmLabel?: string;
  danger?: boolean;
  onConfirm: () => void | Promise<void>;
  onClose: () => void;
}) {
  return (
    <Modal
      open={open}
      title={title}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button
            variant={danger ? 'danger' : 'primary'}
            onClick={async () => {
              await onConfirm();
              onClose();
            }}
          >
            {confirmLabel}
          </Button>
        </>
      }
    >
      <p className="text-[13px] leading-relaxed text-[#4d4d4d]">{message}</p>
    </Modal>
  );
}

export function TableSkeleton({ rows = 5, cols = 4 }: { rows?: number; cols?: number }) {
  return (
    <div className="animate-pulse divide-y divide-[#ebebeb] px-4">
      {Array.from({ length: rows }).map((_, r) => (
        <div key={r} className="flex items-center gap-4 py-3">
          {Array.from({ length: cols }).map((__, c) => (
            <div
              key={c}
              className={`h-3 rounded bg-[#ebebeb] dark:bg-[#262626] ${c === 0 ? 'w-1/4' : 'flex-1'}`}
            />
          ))}
        </div>
      ))}
    </div>
  );
}

export function ToastStack({ items }: { items: ToastItem[] }) {
  return (
    <div className="fixed right-5 bottom-5 z-[80] flex flex-col gap-2">
      {items.map((t) => (
        <div
          key={t.id}
          role={t.kind === 'err' ? 'alert' : 'status'}
          className={`max-w-sm rounded-[8px] px-3.5 py-2.5 text-[13px] font-medium text-white shadow-[0_8px_20px_rgba(0,0,0,0.16)] ${
            t.kind === 'err' ? 'bg-[#c50000]' : t.kind === 'warn' ? 'bg-[#b45309]' : 'bg-[#171717]'
          }`}
        >
          {t.message}
        </div>
      ))}
    </div>
  );
}
