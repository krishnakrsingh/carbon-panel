import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { McpApprovalRecord } from './api';
import {
  APPROVAL_POLL_INTERVAL_MS,
  approvalNotificationBody,
  createApprovalWatcher,
  createBrowserNotificationPort,
  type ApprovalPermission,
  type BrowserNotificationPort,
} from './approvalNotifications';
import { useApprovalNotifications } from './useApprovalNotifications';

function approval(partial: Partial<McpApprovalRecord> & { id: string }): McpApprovalRecord {
  return {
    token_name: 'claude-code',
    tool: 'run_command',
    detail: 'run_command: rm -rf /tmp/build',
    status: 'pending',
    created_epoch: 1_700_000_000,
    expires_epoch: 1_700_001_800,
    ...partial,
  };
}

function mockBrowserPort(permission: ApprovalPermission = 'granted') {
  const show = vi.fn((_title: string, _options?: { body?: string; tag?: string }) => {});
  const requestPermission = vi.fn(async (): Promise<ApprovalPermission> => permission);
  const port: BrowserNotificationPort = {
    supported: true,
    getPermission: () => permission,
    requestPermission,
    show,
  };
  return { ...port, show, requestPermission };
}

/** Flush the async/await chain inside a poll triggered by a timer. */
async function flushMicrotasks(rounds = 12): Promise<void> {
  for (let i = 0; i < rounds; i += 1) {
    await Promise.resolve();
  }
}

describe('useApprovalNotifications (module wiring)', () => {
  it('exports a React hook function', () => {
    expect(typeof useApprovalNotifications).toBe('function');
  });
});

describe('createApprovalWatcher', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });

  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  it('does not notify for approvals already present on the first (baseline) fetch', async () => {
    const list = vi.fn(async () => [
      approval({ id: 'a1' }),
      approval({ id: 'a2', status: 'approved' }),
    ]);
    const onNewPending = vi.fn();
    const port = mockBrowserPort('granted');

    const watcher = createApprovalWatcher({
      listApprovals: list,
      onNewPending,
      browser: port,
    });
    watcher.start();
    await watcher.pollNow();

    expect(list).toHaveBeenCalledTimes(1);
    expect(onNewPending).not.toHaveBeenCalled();
    expect(port.show).not.toHaveBeenCalled();

    // Unchanged list across intervals still must not notify.
    await vi.advanceTimersByTimeAsync(APPROVAL_POLL_INTERVAL_MS);
    await flushMicrotasks();
    expect(onNewPending).not.toHaveBeenCalled();
    expect(port.show).not.toHaveBeenCalled();

    watcher.stop();
  });

  it('notifies exactly once for a pending id that newly appears after baseline', async () => {
    const existing = approval({ id: 'a1' });
    const fresh = approval({ id: 'a2', tool: 'launch_app', token_name: 'codex' });
    const list = vi
      .fn()
      .mockResolvedValueOnce([existing])
      .mockResolvedValue([existing, fresh]);
    const onNewPending = vi.fn();
    const port = mockBrowserPort('granted');

    const watcher = createApprovalWatcher({
      listApprovals: list,
      onNewPending,
      browser: port,
      intervalMs: APPROVAL_POLL_INTERVAL_MS,
    });
    watcher.start();
    await watcher.pollNow();
    expect(onNewPending).not.toHaveBeenCalled();

    await vi.advanceTimersByTimeAsync(APPROVAL_POLL_INTERVAL_MS);
    await flushMicrotasks();

    expect(onNewPending).toHaveBeenCalledTimes(1);
    expect(onNewPending).toHaveBeenCalledWith(expect.objectContaining({ id: 'a2', tool: 'launch_app' }));
    expect(port.show).toHaveBeenCalledTimes(1);
    expect(port.show.mock.calls[0]?.[0]).toContain('launch_app');

    // Same pending id on the next poll must not re-notify.
    await vi.advanceTimersByTimeAsync(APPROVAL_POLL_INTERVAL_MS);
    await flushMicrotasks();
    expect(onNewPending).toHaveBeenCalledTimes(1);
    expect(port.show).toHaveBeenCalledTimes(1);

    watcher.stop();
  });

  it('does not notify for a newly appearing id that is already decided', async () => {
    const list = vi
      .fn()
      .mockResolvedValueOnce([])
      .mockResolvedValue([approval({ id: 'x1', status: 'denied' })]);
    const onNewPending = vi.fn();

    const watcher = createApprovalWatcher({
      listApprovals: list,
      onNewPending,
      browser: mockBrowserPort('granted'),
    });
    watcher.start();
    await watcher.pollNow();

    await vi.advanceTimersByTimeAsync(APPROVAL_POLL_INTERVAL_MS);
    await flushMicrotasks();

    expect(onNewPending).not.toHaveBeenCalled();
    watcher.stop();
  });

  it('never throws when permission is denied and never shows a notification', async () => {
    const port = mockBrowserPort('denied');
    const list = vi
      .fn()
      .mockResolvedValueOnce([])
      .mockResolvedValue([approval({ id: 'z1' })]);

    const watcher = createApprovalWatcher({
      listApprovals: list,
      onNewPending: vi.fn(),
      browser: port,
    });
    watcher.start();
    await watcher.pollNow();

    await expect(
      vi.advanceTimersByTimeAsync(APPROVAL_POLL_INTERVAL_MS).then(() => flushMicrotasks()),
    ).resolves.toBeUndefined();
    expect(port.show).not.toHaveBeenCalled();
    watcher.stop();
  });

  it('silently degrades when the Notification API is unavailable', async () => {
    vi.stubGlobal('Notification', undefined);
    const port = createBrowserNotificationPort();
    expect(port.supported).toBe(false);
    expect(port.getPermission()).toBe('unsupported');
    await expect(port.requestPermission()).resolves.toBe('unsupported');
    expect(() => port.show('title')).not.toThrow();

    // And a watcher wired to the unsupported port still toasts without throwing.
    const onNewPending = vi.fn();
    const watcher = createApprovalWatcher({
      listApprovals: vi
        .fn()
        .mockResolvedValueOnce([])
        .mockResolvedValue([approval({ id: 'q1' })]),
      onNewPending,
      browser: port,
    });
    watcher.start();
    await watcher.pollNow();
    await vi.advanceTimersByTimeAsync(APPROVAL_POLL_INTERVAL_MS);
    await flushMicrotasks();
    expect(onNewPending).toHaveBeenCalledTimes(1);
    watcher.stop();
    vi.unstubAllGlobals();
  });

  it('clears the interval on stop() so polling cleans up', async () => {
    const list = vi.fn(async () => []);
    const watcher = createApprovalWatcher({ listApprovals: list, intervalMs: APPROVAL_POLL_INTERVAL_MS });
    watcher.start();
    await watcher.pollNow();
    expect(list).toHaveBeenCalledTimes(1);
    expect(watcher.isRunning()).toBe(true);

    watcher.stop();
    expect(watcher.isRunning()).toBe(false);

    await vi.advanceTimersByTimeAsync(APPROVAL_POLL_INTERVAL_MS * 4);
    await flushMicrotasks();
    expect(list).toHaveBeenCalledTimes(1);
  });

  it('keeps polling after a rejected fetch and establishes baseline on first success', async () => {
    const list = vi
      .fn()
      .mockRejectedValueOnce(new Error('network down'))
      .mockResolvedValue([approval({ id: 'a1' })]);
    const onError = vi.fn();
    const onNewPending = vi.fn();

    const watcher = createApprovalWatcher({
      listApprovals: list,
      onError,
      onNewPending,
      intervalMs: APPROVAL_POLL_INTERVAL_MS,
    });
    watcher.start();
    await watcher.pollNow();
    expect(onError).toHaveBeenCalledTimes(1);
    expect(onNewPending).not.toHaveBeenCalled();

    await vi.advanceTimersByTimeAsync(APPROVAL_POLL_INTERVAL_MS);
    await flushMicrotasks();
    expect(list).toHaveBeenCalledTimes(2);
    // First successful fetch is the baseline → pre-existing a1 does not notify.
    expect(onNewPending).not.toHaveBeenCalled();

    watcher.stop();
  });

  it('reports the current pending count after every poll', async () => {
    const onPendingCount = vi.fn();
    const watcher = createApprovalWatcher({
      listApprovals: async () => [
        approval({ id: '1' }),
        approval({ id: '2', status: 'denied' }),
        approval({ id: '3' }),
      ],
      onPendingCount,
    });
    watcher.start();
    await watcher.pollNow();
    expect(onPendingCount).toHaveBeenLastCalledWith(2, expect.any(Array));
    watcher.stop();
  });

  it('builds a readable notification body', () => {
    const body = approvalNotificationBody(approval({ id: '1', token_name: 'agent-x', detail: 'do thing' }));
    expect(body).toContain('agent-x');
    expect(body).toContain('do thing');
  });
});

describe('createBrowserNotificationPort with a mocked Notification ctor', () => {
  afterEach(() => {
    vi.unstubAllGlobals();
  });

  function installMockNotification(initialPermission: string, requestResult: string) {
    const state = { permission: initialPermission };
    const requestPermission = vi.fn(async () => {
      state.permission = requestResult;
      return requestResult;
    });
    const ctor = vi.fn(function MockNotification(this: unknown, title: string) {
      return { title };
    });
    Object.defineProperty(ctor, 'permission', {
      get: () => state.permission,
      configurable: true,
    });
    Object.defineProperty(ctor, 'requestPermission', {
      value: requestPermission,
      configurable: true,
    });
    vi.stubGlobal('Notification', ctor);
    return { ctor, requestPermission };
  }

  it('requests permission via the promise API and constructs a notification when granted', async () => {
    const { ctor } = installMockNotification('default', 'granted');

    const port = createBrowserNotificationPort();
    expect(port.supported).toBe(true);
    expect(port.getPermission()).toBe('default');

    await expect(port.requestPermission()).resolves.toBe('granted');
    expect(port.getPermission()).toBe('granted');

    port.show('Approval needed: run_command', { body: 'x', tag: 't' });
    expect(ctor).toHaveBeenCalledTimes(1);
    expect(ctor).toHaveBeenCalledWith(
      'Approval needed: run_command',
      expect.objectContaining({ tag: 't' }),
    );
  });

  it('does not construct when permission is denied', async () => {
    const { ctor } = installMockNotification('denied', 'denied');

    const port = createBrowserNotificationPort();
    await expect(port.requestPermission()).resolves.toBe('denied');
    port.show('nope');
    expect(ctor).not.toHaveBeenCalled();
  });
});
