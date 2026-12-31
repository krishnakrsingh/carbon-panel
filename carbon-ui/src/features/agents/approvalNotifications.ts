// Framework-agnostic polling engine for new MCP approval requests.
//
// The React hook (`useApprovalNotifications`) is a thin wrapper around
// `createApprovalWatcher`. Keeping the polling/diff/notification logic here
// means it can be unit-tested with fake timers and injected ports — no DOM or
// React test renderer required.
//
// It polls the SAME endpoint the Agents page uses:
//   GET /api/mcp/approvals  (agentsApi.listApprovals)
// verified in carbon-server/src/features/mcp/mod.rs and rest.rs.

import type { McpApprovalRecord } from './api';

export const APPROVAL_POLL_INTERVAL_MS = 15_000;

export type ApprovalPermission = 'granted' | 'denied' | 'default' | 'unsupported';

/** Minimal surface over the Web Notification API (easy to mock). */
export interface BrowserNotificationPort {
  readonly supported: boolean;
  getPermission(): ApprovalPermission;
  requestPermission(): Promise<ApprovalPermission>;
  show(title: string, options?: { body?: string; tag?: string }): void;
}

type NotificationCtor = new (title: string, options?: { body?: string; tag?: string }) => unknown;

function getNotificationCtor(): NotificationCtor | undefined {
  return (globalThis as unknown as { Notification?: NotificationCtor }).Notification;
}

/**
 * Production adapter around the real `Notification` global. Every access is
 * guarded so environments without the API (older browsers, non-secure
 * contexts, jsdom-less tests) degrade silently.
 */
export function createBrowserNotificationPort(): BrowserNotificationPort {
  return {
    get supported() {
      return getNotificationCtor() !== undefined;
    },
    getPermission() {
      const N = getNotificationCtor() as unknown as { permission?: string } | undefined;
      return (N?.permission as ApprovalPermission | undefined) ?? 'unsupported';
    },
    async requestPermission() {
      const N = getNotificationCtor() as unknown as
        | {
            permission?: string;
            requestPermission?: (cb?: (permission: string) => void) => Promise<string> | void;
          }
        | undefined;
      if (!N || typeof N.requestPermission !== 'function') return 'unsupported';
      try {
        const result = N.requestPermission();
        if (result && typeof (result as Promise<string>).then === 'function') {
          return (await result) as ApprovalPermission;
        }
        // Legacy callback form (older Safari).
        return await new Promise<ApprovalPermission>((resolve) => {
          try {
            N.requestPermission?.((p) => resolve((p as ApprovalPermission) || 'default'));
          } catch {
            resolve('denied');
          }
        });
      } catch {
        return (N.permission as ApprovalPermission | undefined) || 'denied';
      }
    },
    show(title, options) {
      const N = getNotificationCtor() as unknown as { permission?: string } | undefined;
      const Ctor = getNotificationCtor();
      if (!Ctor || N?.permission !== 'granted') return;
      try {
        new Ctor(title, options);
      } catch {
        /* notifications are best-effort and must never break polling */
      }
    },
  };
}

export interface ApprovalWatcherDeps {
  /** Returns the full approvals list (same shape as GET /api/mcp/approvals). */
  listApprovals: () => Promise<McpApprovalRecord[]>;
  /** Called once for each newly-seen PENDING approval after the baseline. */
  onNewPending?: (approval: McpApprovalRecord) => void;
  /** Called after every successful poll with the current pending count. */
  onPendingCount?: (pendingCount: number, approvals: McpApprovalRecord[]) => void;
  /** Called when a poll fetch fails (polling continues). */
  onError?: (error: unknown) => void;
  /** Browser notification port; pass null/undefined to disable web notifications. */
  browser?: BrowserNotificationPort | null;
  intervalMs?: number;
  /**
   * Persistent seen-id set. The React hook supplies a Set held in a ref so
   * identity survives re-renders / effect re-runs.
   */
  seen?: Set<string>;
  /** Timer injection (tests); defaults to global setInterval/clearInterval. */
  setIntervalFn?: (fn: () => void, ms: number) => ReturnType<typeof setInterval>;
  clearIntervalFn?: (handle: ReturnType<typeof setInterval>) => void;
}

export interface ApprovalWatcher {
  /** Starts the immediate baseline poll and the recurring interval. */
  start(): void;
  /** Clears the interval and stops future notifications. */
  stop(): void;
  /** Awaits the in-flight poll (or starts one) — useful for tests/refresh. */
  pollNow(): Promise<void>;
  isRunning(): boolean;
}

export function approvalNotificationTitle(a: McpApprovalRecord): string {
  return `Approval needed: ${a.tool}`;
}

export function approvalNotificationBody(a: McpApprovalRecord): string {
  const detail = (a.detail || '').replace(/\s+/g, ' ').trim();
  const clipped = detail.length > 160 ? `${detail.slice(0, 157)}…` : detail;
  const who = a.token_name || 'an agent';
  return clipped ? `${who} · ${clipped}` : `${who} requested a privileged call`;
}

/**
 * Create the polling watcher.
 *
 * Baseline rule: the FIRST successful fetch seeds the seen-id set and never
 * notifies for pre-existing approvals. Only pending ids that appear in a later
 * fetch (and were not in the baseline) trigger a toast + browser notification.
 */
export function createApprovalWatcher(deps: ApprovalWatcherDeps): ApprovalWatcher {
  const intervalMs = deps.intervalMs ?? APPROVAL_POLL_INTERVAL_MS;
  const seen = deps.seen ?? new Set<string>();
  const browser = deps.browser ?? null;
  const setTimer = deps.setIntervalFn ?? ((fn: () => void, ms: number) => setInterval(fn, ms));
  const clearTimer = deps.clearIntervalFn ?? ((handle) => clearInterval(handle));

  let baselined = false;
  let timer: ReturnType<typeof setInterval> | null = null;
  let inFlight: Promise<void> | null = null;
  let stopped = false;

  function emitCount(items: McpApprovalRecord[]): void {
    const pending = items.filter((a) => a.status === 'pending').length;
    deps.onPendingCount?.(pending, items);
  }

  function notifyBrowser(a: McpApprovalRecord): void {
    if (!browser || !browser.supported) return;
    try {
      if (browser.getPermission() === 'granted') {
        browser.show(approvalNotificationTitle(a), {
          body: approvalNotificationBody(a),
          tag: `carbon-approval-${a.id}`,
        });
      }
    } catch {
      /* never let the notification path break the poll loop */
    }
  }

  async function poll(): Promise<void> {
    if (inFlight) return inFlight;

    const run = (async (): Promise<void> => {
      let items: McpApprovalRecord[];
      try {
        const data = await deps.listApprovals();
        items = Array.isArray(data) ? data : [];
      } catch (err) {
        // Transient failure: report and keep the interval alive. The baseline
        // is only established after a successful fetch.
        deps.onError?.(err);
        return;
      }
      if (stopped) return;

      if (!baselined) {
        for (const a of items) seen.add(a.id);
        baselined = true;
        emitCount(items);
        return;
      }

      // Append-only for the lifetime of the watcher: an id that has been seen
      // never notifies again, even if the server list transiently omits it.
      // Approval volume is low and ids are short, so the set stays small.
      for (const a of items) {
        if (a.status === 'pending' && !seen.has(a.id)) {
          seen.add(a.id);
          try {
            deps.onNewPending?.(a);
          } catch {
            /* a misbehaving listener must not break the watcher */
          }
          notifyBrowser(a);
        }
      }

      emitCount(items);
    })();

    inFlight = run.finally(() => {
      inFlight = null;
    });
    return inFlight;
  }

  return {
    start() {
      if (timer !== null) return;
      stopped = false;
      void poll();
      timer = setTimer(() => {
        void poll();
      }, intervalMs);
    },
    stop() {
      stopped = true;
      if (timer !== null) {
        clearTimer(timer);
        timer = null;
      }
    },
    pollNow: poll,
    isRunning: () => timer !== null,
  };
}
