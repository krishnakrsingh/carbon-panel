import { describe, expect, it, vi } from 'vitest';
import { renderToStaticMarkup } from 'react-dom/server';
import { ApprovalsPanel } from './ApprovalsPanel';
import type { McpApprovalRecord } from './api';
import type { ApprovalNotificationControls } from './useApprovalNotifications';

function approval(over: Partial<McpApprovalRecord> & { id: string }): McpApprovalRecord {
  return {
    token_name: 'claude-code',
    tool: 'run_command',
    detail: 'run_command: ls -la /srv/app',
    status: 'pending',
    created_epoch: 1_700_000_000,
    expires_epoch: 1_700_001_800,
    ...over,
  };
}

function notifications(
  over: Partial<ApprovalNotificationControls> = {},
): ApprovalNotificationControls {
  return {
    pendingCount: 0,
    approvals: [],
    browserSupported: true,
    permission: 'default',
    enableBrowserNotifications: vi.fn(async () => {}),
    refresh: vi.fn(),
    ...over,
  };
}

describe('ApprovalsPanel (static render)', () => {
  it('renders a pending card with tool, token, risk and large actions', () => {
    const html = renderToStaticMarkup(
      <ApprovalsPanel approvals={[approval({ id: 'a1' })]} onDecide={vi.fn()} />,
    );
    expect(html).toContain('run_command');
    expect(html).toContain('claude-code');
    expect(html).toContain('High risk');
    expect(html).toContain('Approve');
    expect(html).toContain('Deny');
    expect(html).toContain('Payload detail');
    // Touch-friendly sizing is present in markup.
    expect(html).toContain('h-12');
  });

  it('renders the payload text and truncation note', () => {
    const html = renderToStaticMarkup(
      <ApprovalsPanel
        approvals={[approval({ id: 'a1', detail: 'a very specific payload body', detail_truncated: true, detail_len: 4321 })]}
        onDecide={vi.fn()}
      />,
    );
    expect(html).toContain('a very specific payload body');
    expect(html).toContain('2000 characters');
    expect(html).toContain('4321');
  });

  it('shows an empty state when there are no approvals', () => {
    const html = renderToStaticMarkup(<ApprovalsPanel approvals={[]} onDecide={vi.fn()} />);
    expect(html).toContain('No pending approvals');
  });

  it('offers the enable-notifications CTA for an undecided permission', () => {
    const html = renderToStaticMarkup(
      <ApprovalsPanel approvals={[]} onDecide={vi.fn()} notifications={notifications()} />,
    );
    expect(html).toContain('Enable notifications');
  });

  it('hides the CTA and shows blocked state when permission is denied', () => {
    const html = renderToStaticMarkup(
      <ApprovalsPanel
        approvals={[]}
        onDecide={vi.fn()}
        notifications={notifications({ permission: 'denied' })}
      />,
    );
    expect(html).not.toContain('Enable notifications');
    expect(html).toContain('Browser alerts blocked');
  });

  it('renders nothing notification-related when the API is unsupported', () => {
    const html = renderToStaticMarkup(
      <ApprovalsPanel
        approvals={[]}
        onDecide={vi.fn()}
        notifications={notifications({ browserSupported: false, permission: 'unsupported' })}
      />,
    );
    expect(html).not.toContain('Enable notifications');
    expect(html).not.toContain('Browser alerts blocked');
  });

  it('disables the 15-minute grant for high-impact tools', () => {
    const html = renderToStaticMarkup(
      <ApprovalsPanel approvals={[approval({ id: 'a9', tool: 'launch_app' })]} onDecide={vi.fn()} />,
    );
    expect(html).toContain('15-min grant unavailable');
  });

  it('separates pending cards from a collapsible recent-decisions list', () => {
    const html = renderToStaticMarkup(
      <ApprovalsPanel
        approvals={[
          approval({ id: 'p1' }),
          approval({ id: 'r1', status: 'denied', tool: 'system_power' }),
        ]}
        onDecide={vi.fn()}
      />,
    );
    // Pending card for p1 renders its action, and the recent disclosure counts r1.
    expect(html).toContain('Approval Requests');
    expect(html).toContain('Recent decisions (1)');
    // The collapsed recent body is not rendered up-front.
    expect(html).not.toContain('system_power');
  });
});
