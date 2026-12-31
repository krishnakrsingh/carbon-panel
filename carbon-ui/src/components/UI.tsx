import React, { useEffect, useId, useState } from 'react';
import { Check, Copy, Search, X } from 'lucide-react';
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
    primary:
      'bg-primary text-primary-fg border-primary hover:opacity-90',
    secondary:
      'bg-surface text-fg border-line hover:bg-surface-hover hover:border-line-strong',
    danger:
      'bg-danger-subtle text-danger border-danger-border hover:brightness-95 dark:hover:brightness-110',
    ghost:
      'bg-transparent text-fg-secondary border-transparent hover:bg-surface-hover hover:text-fg',
  }[variant];
  const s = size === 'sm' ? 'h-7 px-2.5 text-xs' : 'h-8 px-3 text-[13px]';
  return (
    <button
      {...props}
      className={`inline-flex items-center justify-center gap-1.5 rounded-[6px] border font-medium transition-colors whitespace-nowrap disabled:opacity-50 ${v} ${s} ${className}`}
    />
  );
}

export type BadgeTone = 'neutral' | 'ok' | 'blue' | 'warn' | 'err';

export function Badge({
  tone = 'neutral',
  children,
  className = '',
}: {
  tone?: BadgeTone;
  children: React.ReactNode;
  className?: string;
}) {
  const cls = {
    neutral: 'bg-surface-muted text-fg-secondary border-line',
    ok: 'bg-ok-subtle text-ok border-ok-border',
    blue: 'bg-accent-subtle text-accent border-accent-border',
    warn: 'bg-warn-subtle text-warn border-warn-border',
    err: 'bg-danger-subtle text-danger border-danger-border',
  }[tone];
  return (
    <span className={`inline-flex items-center gap-1.5 rounded-full border px-2 py-0.5 text-[11px] font-medium whitespace-nowrap ${cls} ${className}`}>
      {children}
    </span>
  );
}

export function StatusDot({
  active,
  warn,
  danger,
  pulse = false,
}: {
  active?: boolean;
  warn?: boolean;
  danger?: boolean;
  pulse?: boolean;
}) {
  const c = danger
    ? 'bg-danger'
    : warn
      ? 'bg-warn'
      : active
        ? 'bg-ok'
        : 'bg-fg-faint';
  return (
    <span className="relative inline-flex h-2 w-2 shrink-0 items-center justify-center">
      {pulse && (
        <span className={`absolute inline-flex h-full w-full animate-ping rounded-full opacity-60 ${c}`} />
      )}
      <span className={`relative inline-block h-1.5 w-1.5 rounded-full ${c}`} />
    </span>
  );
}

export function Kbd({ children, className = '' }: { children: React.ReactNode; className?: string }) {
  return (
    <kbd className={`inline-flex items-center rounded border border-line bg-surface-muted px-1.5 py-0.5 font-mono text-[10px] font-medium leading-none text-fg-muted ${className}`}>
      {children}
    </kbd>
  );
}

export function PageHeader({
  title,
  subtitle,
  actions,
  meta,
}: {
  title: React.ReactNode;
  subtitle?: string;
  meta?: React.ReactNode;
  actions?: React.ReactNode;
}) {
  return (
    <div className="mb-5 flex flex-wrap items-end justify-between gap-3 border-b border-line pb-4">
      <div className="min-w-0">
        <div className="flex flex-wrap items-center gap-2">
          <h1 className="text-[20px] font-semibold leading-tight tracking-[-0.025em] text-fg">{title}</h1>
          {meta}
        </div>
        {subtitle && <p className="mt-1 text-[13px] text-fg-muted">{subtitle}</p>}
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
    <div className={`overflow-hidden rounded-[10px] border border-line bg-surface ${className}`}>
      {(title || actions) && (
        <div className="flex flex-wrap items-center justify-between gap-2 border-b border-line px-4 py-2.5">
          <div className="min-w-0">
            {title && <h3 className="text-[13px] font-semibold tracking-[-0.01em] text-fg">{title}</h3>}
            {subtitle && <p className="text-[11.5px] text-fg-muted">{subtitle}</p>}
          </div>
          {actions && <div className="flex items-center gap-2">{actions}</div>}
        </div>
      )}
      <div className={bodyClass}>{children}</div>
    </div>
  );
}

export function StatTile({
  label,
  value,
  hint,
  tone = 'neutral',
  onClick,
}: {
  label: string;
  value: React.ReactNode;
  hint?: React.ReactNode;
  tone?: 'neutral' | 'ok' | 'warn' | 'err' | 'blue';
  onClick?: () => void;
}) {
  const dotProps =
    tone === 'ok'
      ? { active: true }
      : tone === 'warn'
        ? { warn: true }
        : tone === 'err'
          ? { danger: true }
          : null;
  const valueTone =
    tone === 'ok'
      ? 'text-ok'
      : tone === 'warn'
        ? 'text-warn'
        : tone === 'err'
          ? 'text-danger'
          : tone === 'blue'
            ? 'text-accent'
            : 'text-fg';

  const body = (
    <>
      <div className="flex items-center justify-between gap-2">
        <span className="font-mono text-[10.5px] font-medium uppercase tracking-[0.06em] text-fg-muted">
          {label}
        </span>
        {dotProps && <StatusDot {...dotProps} />}
      </div>
      <div className={`mt-2 font-mono text-[22px] font-semibold leading-none tracking-[-0.03em] tabular-nums ${valueTone}`}>
        {value}
      </div>
      {hint && <div className="mt-1.5 text-[11.5px] text-fg-muted">{hint}</div>}
    </>
  );

  if (onClick) {
    return (
      <button
        type="button"
        onClick={onClick}
        className="w-full rounded-[10px] border border-line bg-surface p-3.5 text-left transition-colors hover:border-line-strong hover:bg-surface-hover"
      >
        {body}
      </button>
    );
  }
  return (
    <div className="rounded-[10px] border border-line bg-surface p-3.5">
      {body}
    </div>
  );
}

export interface TabItem<T extends string = string> {
  id: T;
  label: string;
  count?: number;
  icon?: React.ComponentType<{ className?: string }>;
  tone?: 'neutral' | 'warn' | 'err';
}

export function Tabs<T extends string>({
  items,
  active,
  onChange,
  variant = 'underline',
  className = '',
  ariaLabel = 'Tabs',
}: {
  items: TabItem<T>[];
  active: T;
  onChange: (id: T) => void;
  variant?: 'underline' | 'pill';
  className?: string;
  ariaLabel?: string;
}) {
  if (variant === 'pill') {
    return (
      <div
        role="tablist"
        aria-label={ariaLabel}
        className={`inline-flex max-w-full items-center gap-0.5 overflow-x-auto rounded-[8px] border border-line bg-surface-muted p-0.5 ${className}`}
      >
        {items.map((item) => {
          const isActive = item.id === active;
          const Icon = item.icon;
          return (
            <button
              key={item.id}
              type="button"
              role="tab"
              aria-selected={isActive}
              onClick={() => onChange(item.id)}
              className={`inline-flex h-7 shrink-0 items-center gap-1.5 rounded-[6px] px-2.5 text-[12.5px] font-medium whitespace-nowrap transition-colors ${
                isActive
                  ? 'bg-surface text-fg border border-line'
                  : 'border border-transparent text-fg-muted hover:text-fg'
              }`}
            >
              {Icon && <Icon className={`h-3.5 w-3.5 shrink-0 ${isActive ? 'text-accent' : 'text-fg-faint'}`} />}
              <span>{item.label}</span>
              {typeof item.count === 'number' && item.count > 0 && (
                <span
                  className={`rounded-full px-1.5 py-px font-mono text-[10px] font-semibold tabular-nums ${
                    item.tone === 'err'
                      ? 'bg-danger-subtle text-danger'
                      : item.tone === 'warn'
                        ? 'bg-warn-subtle text-warn'
                        : 'bg-surface-hover text-fg-secondary'
                  }`}
                >
                  {item.count}
                </span>
              )}
            </button>
          );
        })}
      </div>
    );
  }

  return (
    <div
      role="tablist"
      aria-label={ariaLabel}
      className={`flex max-w-full items-center gap-1 overflow-x-auto border-b border-line ${className}`}
    >
      {items.map((item) => {
        const isActive = item.id === active;
        const Icon = item.icon;
        return (
          <button
            key={item.id}
            type="button"
            role="tab"
            aria-selected={isActive}
            onClick={() => onChange(item.id)}
            className={`relative -mb-px inline-flex h-9 shrink-0 items-center gap-1.5 border-b-2 px-3 text-[13px] font-medium whitespace-nowrap transition-colors ${
              isActive
                ? 'border-fg text-fg'
                : 'border-transparent text-fg-muted hover:border-line-strong hover:text-fg'
            }`}
          >
            {Icon && <Icon className={`h-3.5 w-3.5 shrink-0 ${isActive ? 'text-fg' : 'text-fg-faint'}`} />}
            <span>{item.label}</span>
            {typeof item.count === 'number' && item.count > 0 && (
              <span
                className={`rounded-full px-1.5 py-px font-mono text-[10px] font-semibold tabular-nums ${
                  item.tone === 'err'
                    ? 'bg-danger-subtle text-danger'
                    : item.tone === 'warn'
                      ? 'bg-warn-subtle text-warn'
                      : 'bg-surface-muted text-fg-secondary'
                }`}
              >
                {item.count}
              </span>
            )}
          </button>
        );
      })}
    </div>
  );
}

export function Callout({
  tone = 'info',
  title,
  children,
  action,
  className = '',
}: {
  tone?: 'info' | 'ok' | 'warn' | 'danger';
  title?: React.ReactNode;
  children: React.ReactNode;
  action?: React.ReactNode;
  className?: string;
}) {
  const cls = {
    info: 'border-accent-border bg-accent-subtle text-fg-secondary',
    ok: 'border-ok-border bg-ok-subtle text-ok',
    warn: 'border-warn-border bg-warn-subtle text-warn',
    danger: 'border-danger-border bg-danger-subtle text-danger',
  }[tone];
  return (
    <div className={`flex flex-wrap items-center justify-between gap-3 rounded-[8px] border px-3.5 py-2.5 text-[12.5px] ${cls} ${className}`}>
      <div className="min-w-0 flex-1">
        {title && <div className="font-semibold">{title}</div>}
        <div className={title ? 'mt-0.5 opacity-90' : ''}>{children}</div>
      </div>
      {action && <div className="shrink-0">{action}</div>}
    </div>
  );
}

export function CopyField({
  value,
  label,
  className = '',
}: {
  value: string;
  label?: string;
  className?: string;
}) {
  const [copied, setCopied] = useState(false);
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(value);
      setCopied(true);
      setTimeout(() => setCopied(false), 1600);
    } catch {
      /* ignore */
    }
  };
  return (
    <div className={className}>
      {label && (
        <div className="mb-1 font-mono text-[10.5px] font-medium uppercase tracking-[0.06em] text-fg-muted">
          {label}
        </div>
      )}
      <div className="flex items-center gap-2 rounded-[6px] border border-line bg-surface-muted px-2.5 py-1.5">
        <code className="min-w-0 flex-1 truncate font-mono text-[12px] text-fg">{value}</code>
        <button
          type="button"
          onClick={copy}
          aria-label={copied ? 'Copied' : 'Copy value'}
          className="inline-flex h-6 w-6 shrink-0 items-center justify-center rounded-[5px] text-fg-muted transition-colors hover:bg-surface-hover hover:text-fg"
        >
          {copied ? <Check className="h-3.5 w-3.5 text-ok" /> : <Copy className="h-3.5 w-3.5" />}
        </button>
      </div>
    </div>
  );
}

export function FilterBar({
  query,
  onQueryChange,
  placeholder = 'Filter…',
  children,
}: {
  query: string;
  onQueryChange: (v: string) => void;
  placeholder?: string;
  children?: React.ReactNode;
}) {
  return (
    <div className="flex flex-wrap items-center gap-2">
      <div className="relative">
        <Search className="pointer-events-none absolute top-2 left-2.5 h-3.5 w-3.5 text-fg-faint" />
        <input
          value={query}
          onChange={(e) => onQueryChange(e.target.value)}
          placeholder={placeholder}
          className="h-8 w-56 rounded-[6px] border border-line bg-surface pl-8 pr-3 text-[12.5px] text-fg placeholder:text-fg-faint outline-none transition-colors focus:border-line-strong"
        />
      </div>
      {children}
    </div>
  );
}

export function ImpactList({
  items,
  heading = 'Expected impact',
}: {
  items: Array<{ label: string; tone?: 'neutral' | 'ok' | 'warn' | 'err' }>;
  heading?: string;
}) {
  return (
    <div className="rounded-[8px] border border-line bg-surface-muted p-3">
      <div className="mb-1.5 font-mono text-[10px] font-semibold uppercase tracking-[0.06em] text-fg-muted">
        {heading}
      </div>
      <ul className="space-y-1 text-[12px] text-fg-secondary">
        {items.map((item, i) => (
          <li key={i} className="flex items-center gap-2">
            <StatusDot
              active={item.tone === 'ok'}
              warn={item.tone === 'warn'}
              danger={item.tone === 'err'}
            />
            <span>{item.label}</span>
          </li>
        ))}
      </ul>
    </div>
  );
}

export function Skeleton({ className = 'h-4 w-full' }: { className?: string }) {
  return <div className={`animate-pulse rounded bg-surface-muted ${className}`} />;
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
  const titleId = useId();
  useEffect(() => {
    if (!open) return;
    const h = (e: KeyboardEvent) => { if (e.key === 'Escape') onClose(); };
    window.addEventListener('keydown', h);
    return () => window.removeEventListener('keydown', h);
  }, [open, onClose]);

  if (!open) return null;
  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/55 p-4 backdrop-blur-[2px]" onClick={onClose}>
      <div
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        className={`flex max-h-[88vh] w-full flex-col overflow-hidden rounded-[12px] border border-line bg-surface shadow-[0_16px_48px_rgba(0,0,0,0.45)] ${wide ? 'max-w-3xl' : 'max-w-xl'}`}
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center justify-between border-b border-line px-5 py-3.5">
          <h3 id={titleId} className="text-[14.5px] font-semibold tracking-[-0.02em] text-fg">{title}</h3>
          <button onClick={onClose} aria-label="Close dialog" className="rounded-[6px] p-1 text-fg-muted hover:bg-surface-hover hover:text-fg">
            <X className="h-4 w-4" />
          </button>
        </div>
        <div className="flex-1 overflow-y-auto p-5">{children}</div>
        {footer && <div className="flex items-center justify-end gap-2 border-t border-line bg-surface-muted px-5 py-3">{footer}</div>}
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
    <div className="fixed inset-0 z-50 flex justify-end bg-black/45 backdrop-blur-[1px]" onClick={onClose}>
      <div
        className="flex h-full w-full max-w-2xl flex-col border-l border-line bg-surface shadow-[-12px_0_36px_rgba(0,0,0,0.35)]"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center justify-between border-b border-line px-5 py-3.5">
          <div>
            <h3 className="text-[15px] font-semibold tracking-[-0.02em] text-fg">{title}</h3>
            {subtitle && <p className="font-mono text-[11.5px] text-fg-muted">{subtitle}</p>}
          </div>
          <button onClick={onClose} aria-label="Close drawer" className="rounded-[6px] p-1.5 text-fg-muted hover:bg-surface-hover hover:text-fg">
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
      <div className="mb-3 flex h-10 w-10 items-center justify-center rounded-[10px] border border-line bg-surface-muted text-fg-muted">
        {icon}
      </div>
      <div className="text-[13.5px] font-semibold text-fg">{title}</div>
      <p className="mt-1 max-w-sm text-[12.5px] text-fg-muted">{desc}</p>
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
      <p className="text-[13px] leading-relaxed text-fg-secondary">{message}</p>
    </Modal>
  );
}

export function TableSkeleton({ rows = 5, cols = 4 }: { rows?: number; cols?: number }) {
  return (
    <div className="animate-pulse divide-y divide-line px-4">
      {Array.from({ length: rows }).map((_, r) => (
        <div key={r} className="flex items-center gap-4 py-3">
          {Array.from({ length: cols }).map((__, c) => (
            <div
              key={c}
              className={`h-3 rounded bg-surface-muted ${c === 0 ? 'w-1/4' : 'flex-1'}`}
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
          className={`max-w-sm rounded-[8px] border px-3.5 py-2.5 text-[13px] font-medium shadow-[0_8px_24px_rgba(0,0,0,0.3)] ${
            t.kind === 'err'
              ? 'border-danger-border bg-danger-subtle text-danger'
              : t.kind === 'warn'
                ? 'border-warn-border bg-warn-subtle text-warn'
                : 'border-line-strong bg-surface text-fg'
          }`}
        >
          {t.message}
        </div>
      ))}
    </div>
  );
}
