import { useCallback, useEffect, useRef, useState } from 'react';
import { agentsApi, type McpApprovalRecord } from './api';
import {
  APPROVAL_POLL_INTERVAL_MS,
  createApprovalWatcher,
  createBrowserNotificationPort,
  type ApprovalPermission,
  type ApprovalWatcher,
  type BrowserNotificationPort,
} from './approvalNotifications';

export interface ApprovalNotificationControls {
  /** Current number of pending approvals (drives the nav badge). */
  pendingCount: number;
  /**
   * Latest full approval list from the poller (all statuses, newest order as
   * returned by the server). The global modal filters `pending` itself.
   */
  approvals: McpApprovalRecord[];
  /** False where the Web Notification API is unavailable. */
  browserSupported: boolean;
  /** Current Notification permission (or 'unsupported'). */
  permission: ApprovalPermission;
  /** Must be called from a user gesture (button click) to request permission. */
  enableBrowserNotifications: () => Promise<void>;
  /** Trigger an immediate poll (e.g. right after an approval decision). */
  refresh: () => void;
}

export interface UseApprovalNotificationsOptions {
  /** Polling runs only while enabled (pass `!!user`). */
  enabled: boolean;
  /** In-app toast sink (App's `toast`). */
  onToast?: (message: string, kind?: 'ok' | 'err' | 'warn') => void;
  intervalMs?: number;
  /** Test/override injection for the browser notification port. */
  browserPort?: BrowserNotificationPort;
}

/**
 * Global approval-notification hook. Polls GET /api/mcp/approvals on an
 * interval while enabled, keeps seen approval ids in a ref, and raises an
 * in-app toast (+ optional Web Notification) only for approvals that appear
 * after the initial baseline fetch.
 */
export function useApprovalNotifications(
  options: UseApprovalNotificationsOptions,
): ApprovalNotificationControls {
  const { enabled, intervalMs = APPROVAL_POLL_INTERVAL_MS, browserPort } = options;

  // Always call the latest toast without recreating the watcher.
  const toastRef = useRef(options.onToast);
  toastRef.current = options.onToast;

  // Seen approval ids live in a ref for the lifetime of the component.
  const seenIdsRef = useRef<Set<string>>(new Set());
  const watcherRef = useRef<ApprovalWatcher | null>(null);

  const [port] = useState<BrowserNotificationPort>(
    () => browserPort ?? createBrowserNotificationPort(),
  );
  const [permission, setPermission] = useState<ApprovalPermission>(() => port.getPermission());
  const [pendingCount, setPendingCount] = useState(0);
  const [approvals, setApprovals] = useState<McpApprovalRecord[]>([]);

  useEffect(() => {
    if (!enabled) return;

    const watcher = createApprovalWatcher({
      seen: seenIdsRef.current,
      intervalMs,
      browser: port,
      listApprovals: () => agentsApi.listApprovals(),
      onPendingCount: (count, items) => {
        setPendingCount(count);
        setApprovals(Array.isArray(items) ? items : []);
      },
      onNewPending: (approval: McpApprovalRecord) => {
        toastRef.current?.(`Approval needed: ${approval.tool} (${approval.token_name})`, 'warn');
      },
    });

    watcherRef.current = watcher;
    watcher.start();

    return () => {
      watcher.stop();
      if (watcherRef.current === watcher) watcherRef.current = null;
    };
  }, [enabled, intervalMs, port]);

  const enableBrowserNotifications = useCallback(async () => {
    if (!port.supported) return;
    const result = await port.requestPermission();
    setPermission(result);
  }, [port]);

  const refresh = useCallback(() => {
    void watcherRef.current?.pollNow();
  }, []);

  return {
    pendingCount,
    approvals,
    browserSupported: port.supported,
    permission,
    enableBrowserNotifications,
    refresh,
  };
}
