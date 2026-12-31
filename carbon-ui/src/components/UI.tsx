import React, { useState } from 'react';
import * as DialogPrimitive from '@radix-ui/react-dialog';
import * as TabsPrimitive from '@radix-ui/react-tabs';
import { cva, type VariantProps } from 'class-variance-authority';
import { Check, Copy, Search, X } from 'lucide-react';
import type { ToastItem } from '../lib/api';
import { cn } from '../lib/cn';

const buttonVariants = cva(
  'inline-flex items-center justify-center gap-1.5 rounded-lg font-medium whitespace-nowrap transition-all disabled:opacity-45 disabled:pointer-events-none select-none',
  {
    variants: {
      variant: {
        primary: 'bg-primary text-primary-fg hover:opacity-90',
        secondary: 'bg-surface-muted text-fg hover:bg-surface-hover',
        danger: 'bg-danger-subtle text-danger hover:brightness-110',
        ghost: 'bg-transparent text-fg-secondary hover:bg-surface-hover hover:text-fg',
      },
      size: {
        sm: 'h-7.5 px-3 text-[12px]',
        md: 'h-8.5 px-3.5 text-[13px]',
      },
    },
    defaultVariants: {
      variant: 'secondary',
      size: 'md',
    },
  },
);

export function Button({
  variant,
  size,
  className,
  ...props
}: React.ButtonHTMLAttributes<HTMLButtonElement> & VariantProps<typeof buttonVariants>) {
  return <button {...props} className={cn(buttonVariants({ variant, size }), className)} />;
}

const badgeVariants = cva(
  'inline-flex items-center gap-1.5 rounded-full px-2 py-0.5 text-[11px] font-medium whitespace-nowrap',
  {
    variants: {
      tone: {
        neutral: 'bg-surface-muted text-fg-secondary',
        ok: 'bg-ok-subtle text-ok',
        blue: 'bg-accent-subtle text-accent',
        warn: 'bg-warn-subtle text-warn',
        err: 'bg-danger-subtle text-danger',
      },
    },
    defaultVariants: {
      tone: 'neutral',
    },
  },
);

export type BadgeTone = 'neutral' | 'ok' | 'blue' | 'warn' | 'err';

export function Badge({
  tone = 'neutral',
  children,
  className,
}: {
  tone?: BadgeTone;
  children: React.ReactNode;
  className?: string;
}) {
  return <span className={cn(badgeVariants({ tone }), className)}>{children}</span>;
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
        <span className={cn('absolute inline-flex h-full w-full animate-ping rounded-full opacity-55', c)} />
      )}
      <span className={cn('relative inline-block h-1.5 w-1.5 rounded-full', c)} />
    </span>
  );
}

export function Kbd({ children, className }: { children: React.ReactNode; className?: string }) {
  return (
    <kbd
      className={cn(
        'inline-flex items-center rounded-md bg-surface-active px-1.5 py-0.5 font-mono text-[10px] font-medium leading-none text-fg-muted',
        className,
      )}
    >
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
    <div className="mb-6 flex flex-wrap items-end justify-between gap-4">
      <div className="min-w-0">
        <div className="flex flex-wrap items-center gap-2.5">
          <h1 className="text-[22px] font-semibold leading-tight tracking-[-0.03em] text-fg">{title}</h1>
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
  className,
  bodyClass = 'p-5',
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
    <div className={cn('overflow-hidden rounded-xl bg-surface', className)}>
      {(title || actions) && (
        <div className="flex flex-wrap items-center justify-between gap-2 px-5 pt-4 pb-2">
          <div className="min-w-0">
            {title && <h3 className="text-[13.5px] font-semibold tracking-[-0.01em] text-fg">{title}</h3>}
            {subtitle && <p className="mt-0.5 text-[12px] text-fg-muted">{subtitle}</p>}
          </div>
          {actions && <div className="flex items-center gap-1.5">{actions}</div>}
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
      <div className="text-[12px] font-medium text-fg-muted">{label}</div>
      <div className={cn('mt-2 text-[24px] font-semibold leading-none tracking-[-0.03em] tabular-nums', valueTone)}>
        {value}
      </div>
      {hint && <div className="mt-1.5 text-[11.5px] text-fg-faint">{hint}</div>}
    </>
  );

  if (onClick) {
    return (
      <button
        type="button"
        onClick={onClick}
        className="w-full rounded-xl bg-surface px-4 py-4 text-left transition-colors hover:bg-surface-hover"
      >
        {body}
      </button>
    );
  }
  return <div className="rounded-xl bg-surface px-4 py-4">{body}</div>;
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
  variant = 'pill',
  className,
  ariaLabel = 'Tabs',
}: {
  items: TabItem<T>[];
  active: T;
  onChange: (id: T) => void;
  variant?: 'underline' | 'pill';
  className?: string;
  ariaLabel?: string;
}) {
  return (
    <TabsPrimitive.Root
      value={active}
      onValueChange={(v) => onChange(v as T)}
      className={cn('max-w-full', className)}
    >
      <TabsPrimitive.List
        aria-label={ariaLabel}
        className={cn(
          variant === 'pill'
            ? 'inline-flex max-w-full items-center gap-1 overflow-x-auto rounded-lg bg-surface p-1'
            : 'flex max-w-full items-center gap-1 overflow-x-auto',
        )}
      >
        {items.map((item) => {
          const isActive = item.id === active;
          const Icon = item.icon;
          return (
            <TabsPrimitive.Trigger
              key={item.id}
              value={item.id}
              className={cn(
                'inline-flex shrink-0 items-center gap-1.5 rounded-md text-[12.5px] font-medium whitespace-nowrap transition-colors outline-none',
                variant === 'pill'
                  ? cn(
                      'h-7.5 px-3',
                      isActive ? 'bg-surface-active text-fg' : 'text-fg-muted hover:text-fg',
                    )
                  : cn(
                      'h-8.5 px-3',
                      isActive ? 'bg-surface text-fg' : 'text-fg-muted hover:bg-surface-hover hover:text-fg',
                    ),
              )}
            >
              {Icon && <Icon className={cn('h-3.5 w-3.5 shrink-0', isActive ? 'text-fg' : 'text-fg-faint')} />}
              <span>{item.label}</span>
              {typeof item.count === 'number' && item.count > 0 && (
                <span
                  className={cn(
                    'rounded-full px-1.5 py-px font-mono text-[10px] font-semibold tabular-nums',
                    item.tone === 'err'
                      ? 'bg-danger-subtle text-danger'
                      : item.tone === 'warn'
                        ? 'bg-warn-subtle text-warn'
                        : 'bg-surface-hover text-fg-secondary',
                  )}
                >
                  {item.count}
                </span>
              )}
            </TabsPrimitive.Trigger>
          );
        })}
      </TabsPrimitive.List>
    </TabsPrimitive.Root>
  );
}

export function Callout({
  tone = 'info',
  title,
  children,
  action,
  className,
}: {
  tone?: 'info' | 'ok' | 'warn' | 'danger';
  title?: React.ReactNode;
  children: React.ReactNode;
  action?: React.ReactNode;
  className?: string;
}) {
  const cls = {
    info: 'bg-accent-subtle text-fg-secondary',
    ok: 'bg-ok-subtle text-ok',
    warn: 'bg-warn-subtle text-warn',
    danger: 'bg-danger-subtle text-danger',
  }[tone];
  return (
    <div className={cn('flex flex-wrap items-center justify-between gap-3 rounded-xl px-4 py-3 text-[12.5px]', cls, className)}>
      <div className="min-w-0 flex-1">
        {title && <div className="font-semibold text-fg">{title}</div>}
        <div className={title ? 'mt-0.5 opacity-90' : ''}>{children}</div>
      </div>
      {action && <div className="shrink-0">{action}</div>}
    </div>
  );
}

export function CopyField({
  value,
  label,
  className,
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
      {label && <div className="mb-1 text-[11.5px] font-medium text-fg-muted">{label}</div>}
      <div className="flex items-center gap-2 rounded-lg bg-surface-muted px-3 py-2">
        <code className="min-w-0 flex-1 truncate font-mono text-[12px] text-fg">{value}</code>
        <button
          type="button"
          onClick={copy}
          aria-label={copied ? 'Copied' : 'Copy value'}
          className="inline-flex h-6 w-6 shrink-0 items-center justify-center rounded-md text-fg-muted transition-colors hover:bg-surface-hover hover:text-fg"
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
        <Search className="pointer-events-none absolute top-2.5 left-3 h-3.5 w-3.5 text-fg-faint" />
        <input
          value={query}
          onChange={(e) => onQueryChange(e.target.value)}
          placeholder={placeholder}
          className="h-8.5 w-56 rounded-lg bg-surface pl-8.5 pr-3 text-[12.5px] text-fg placeholder:text-fg-faint outline-none transition-colors focus:bg-surface-hover"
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
    <div className="rounded-lg bg-surface-muted p-3.5">
      <div className="mb-2 text-[11px] font-medium text-fg-muted">{heading}</div>
      <ul className="space-y-1.5 text-[12.5px] text-fg-secondary">
        {items.map((item, i) => (
          <li key={i} className="flex items-center gap-2.5">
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
  return <div className={cn('animate-pulse rounded-md bg-surface-muted', className)} />;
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
  return (
    <DialogPrimitive.Root open={open} onOpenChange={(next) => { if (!next) onClose(); }}>
      <DialogPrimitive.Portal>
        <DialogPrimitive.Overlay className="fixed inset-0 z-50 bg-black/60 backdrop-blur-[3px]" />
        <DialogPrimitive.Content
          aria-describedby={undefined}
          className={cn(
            'fixed top-1/2 left-1/2 z-50 flex max-h-[88vh] w-[calc(100%-2rem)] -translate-x-1/2 -translate-y-1/2 flex-col overflow-hidden rounded-2xl bg-surface shadow-[0_24px_64px_rgba(0,0,0,0.55)] outline-none',
            wide ? 'max-w-3xl' : 'max-w-xl',
          )}
        >
          <div className="flex items-center justify-between px-5 pt-4 pb-3">
            <DialogPrimitive.Title className="text-[15px] font-semibold tracking-[-0.02em] text-fg">
              {title}
            </DialogPrimitive.Title>
            <DialogPrimitive.Close
              aria-label="Close dialog"
              className="rounded-lg p-1.5 text-fg-muted transition-colors hover:bg-surface-hover hover:text-fg"
            >
              <X className="h-4 w-4" />
            </DialogPrimitive.Close>
          </div>
          <div className="flex-1 overflow-y-auto px-5 pb-5">{children}</div>
          {footer && (
            <div className="flex items-center justify-end gap-2 bg-surface-muted px-5 py-3">
              {footer}
            </div>
          )}
        </DialogPrimitive.Content>
      </DialogPrimitive.Portal>
    </DialogPrimitive.Root>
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
  return (
    <DialogPrimitive.Root open={open} onOpenChange={(next) => { if (!next) onClose(); }}>
      <DialogPrimitive.Portal>
        <DialogPrimitive.Overlay className="fixed inset-0 z-50 bg-black/50 backdrop-blur-[2px]" />
        <DialogPrimitive.Content
          aria-describedby={undefined}
          className="fixed inset-y-0 right-0 z-50 flex h-full w-full max-w-2xl flex-col bg-surface shadow-[-16px_0_48px_rgba(0,0,0,0.45)] outline-none"
        >
          <div className="flex items-center justify-between px-5 py-4">
            <div>
              <DialogPrimitive.Title className="text-[15px] font-semibold tracking-[-0.02em] text-fg">
                {title}
              </DialogPrimitive.Title>
              {subtitle && <p className="font-mono text-[11.5px] text-fg-muted">{subtitle}</p>}
            </div>
            <DialogPrimitive.Close
              aria-label="Close drawer"
              className="rounded-lg p-1.5 text-fg-muted transition-colors hover:bg-surface-hover hover:text-fg"
            >
              <X className="h-4 w-4" />
            </DialogPrimitive.Close>
          </div>
          <div className="flex-1 overflow-y-auto px-5 pb-5">{children}</div>
        </DialogPrimitive.Content>
      </DialogPrimitive.Portal>
    </DialogPrimitive.Root>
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
    <div className="flex flex-col items-center justify-center px-6 py-10 text-center">
      <div className="mb-3 flex h-10 w-10 items-center justify-center rounded-xl bg-surface-muted text-fg-muted">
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
    <div className="animate-pulse space-y-2 p-4">
      {Array.from({ length: rows }).map((_, r) => (
        <div key={r} className="flex items-center gap-4 py-2">
          {Array.from({ length: cols }).map((__, c) => (
            <div
              key={c}
              className={cn('h-3 rounded bg-surface-muted', c === 0 ? 'w-1/4' : 'flex-1')}
            />
          ))}
        </div>
      ))}
    </div>
  );
}

export function ToastStack({ items }: { items: ToastItem[] }) {
  // Kept for backwards compatibility; App.tsx uses Sonner's <Toaster />.
  if (items.length === 0) return null;
  return null;
}
