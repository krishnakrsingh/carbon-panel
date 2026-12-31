// @vitest-environment jsdom
import '@testing-library/jest-dom/vitest';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';

// Only used by the built-in decider test; injected-onDecide tests never call it.
vi.mock('./api', () => ({
  agentsApi: {
    decideApproval: vi.fn(),
  },
}));

import { GlobalApprovalModal } from './GlobalApprovalModal';
import { agentsApi, type McpApprovalRecord } from './api';

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
  vi.restoreAllMocks();
});

function approval(over: Partial<McpApprovalRecord> & { id: string }): McpApprovalRecord {
  return {
    token_name: 'claude-code',
    tool: 'read_file',
    detail: 'read_file: /srv/app/config.yml',
    status: 'pending',
    created_epoch: 1_700_000_000,
    expires_epoch: 1_700_001_800,
    ...over,
  };
}

function renderModal(
  approvals: McpApprovalRecord[],
  onDecide = vi.fn(async () => {}),
  extra: Partial<Parameters<typeof GlobalApprovalModal>[0]> = {},
) {
  const props = {
    approvals,
    onDecide,
    onOpenAgents: vi.fn(),
    ...extra,
  };
  const utils = render(<GlobalApprovalModal {...props} />);
  return { ...utils, onDecide, onOpenAgents: props.onOpenAgents };
}

describe('GlobalApprovalModal', () => {
  it('renders the oldest pending approval with tool, token, detail and queue position', () => {
    renderModal([
      approval({ id: 'a2', tool: 'list_tokens', detail: 'payload-beta', created_epoch: 200 }),
      approval({ id: 'a1', tool: 'read_file', detail: 'payload-alpha', created_epoch: 100 }),
    ]);

    const dialog = screen.getByRole('dialog');
    expect(dialog).toHaveAttribute('aria-modal', 'true');
    expect(dialog).toHaveAttribute('aria-labelledby', 'global-approval-title');
    // Oldest (a1) is shown first even though a2 was first in the array.
    expect(screen.getByText('read_file')).toBeInTheDocument();
    expect(screen.getByText('payload-alpha')).toBeInTheDocument();
    expect(screen.getByText('claude-code')).toBeInTheDocument();
    expect(screen.getByText('1 of 2')).toBeInTheDocument();
    // The newer approval is queued, not rendered.
    expect(screen.queryByText('payload-beta')).not.toBeInTheDocument();
  });

  it('calls onDecide with approve and advances the queue to the next approval', async () => {
    const decide = vi.fn(async () => {});
    renderModal(
      [
        approval({ id: 'a1', tool: 'read_file', detail: 'payload-alpha', created_epoch: 100 }),
        approval({ id: 'a2', tool: 'list_tokens', detail: 'payload-beta', created_epoch: 200 }),
      ],
      decide,
    );

    fireEvent.click(screen.getByRole('button', { name: 'Approve read_file' }));

    await waitFor(() =>
      expect(decide).toHaveBeenCalledWith(expect.objectContaining({ id: 'a1' }), 'approve'),
    );
    // Queue advances: a1 content leaves, a2 appears.
    await waitFor(() => expect(screen.getByText('list_tokens')).toBeInTheDocument());
    expect(screen.queryByText('payload-alpha')).not.toBeInTheDocument();
    expect(screen.getByText('payload-beta')).toBeInTheDocument();
    expect(screen.getByText('1 of 1')).toBeInTheDocument();
  });

  it('calls onDecide with deny when Deny is clicked', async () => {
    const decide = vi.fn(async () => {});
    renderModal([approval({ id: 'a1', tool: 'read_file' })], decide);

    fireEvent.click(screen.getByRole('button', { name: 'Deny read_file' }));

    await waitFor(() =>
      expect(decide).toHaveBeenCalledWith(expect.objectContaining({ id: 'a1' }), 'deny'),
    );
    // Last approval decided -> dialog closes itself.
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('hides the 15-minute grant for high-risk tools and shows the rationale', () => {
    renderModal([approval({ id: 'h1', tool: 'run_command', detail: 'rm -rf /' })]);

    expect(screen.getByText('run_command')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /for 15 minutes/i })).not.toBeInTheDocument();
    expect(screen.getByText(/cannot be pre-approved for 15 minutes/i)).toBeInTheDocument();
    expect(screen.getByText('per-call approval')).toBeInTheDocument();
  });

  it('offers the 15-minute grant for lower-risk tools', () => {
    renderModal([approval({ id: 'l1', tool: 'read_file' })]);
    expect(screen.getByRole('button', { name: /Approve read_file for 15 minutes/i })).toBeInTheDocument();
  });

  it('minimizes on Escape without deciding and reopens from the pill', async () => {
    const decide = vi.fn(async () => {});
    renderModal([approval({ id: 'a1', tool: 'read_file' })], decide);

    fireEvent.keyDown(screen.getByRole('dialog'), { key: 'Escape' });

    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(decide).not.toHaveBeenCalled();

    const pill = screen.getByRole('button', { name: /Reopen approval dialog/i });
    fireEvent.click(pill);
    expect(await screen.findByRole('dialog')).toBeInTheDocument();
    expect(decide).not.toHaveBeenCalled();
  });

  it('keeps the dialog open and shows an inline error when the decision fails', async () => {
    const decide = vi.fn(async () => {
      throw new Error('network down');
    });
    renderModal([approval({ id: 'a1', tool: 'read_file' })], decide);

    fireEvent.click(screen.getByRole('button', { name: 'Deny read_file' }));

    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent('network down');
    // Still on the same approval so the operator can retry.
    expect(screen.getByRole('dialog')).toBeInTheDocument();
    expect(screen.getByText('read_file')).toBeInTheDocument();
    expect(decide).toHaveBeenCalledTimes(1);
  });

  it('renders nothing when hidden (agents page owns the full panel)', () => {
    const { container } = renderModal(
      [approval({ id: 'a1' })],
      vi.fn(),
      { hidden: true },
    );
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /Reopen approval/i })).not.toBeInTheDocument();
    expect(container).toBeEmptyDOMElement();
  });

  it('routes to the Agents page via the Open Agents action', () => {
    const { onOpenAgents } = renderModal([approval({ id: 'a1' })]);
    fireEvent.click(screen.getByRole('button', { name: /Open full approvals in Agents/i }));
    expect(onOpenAgents).toHaveBeenCalledTimes(1);
  });

  it('falls back to agentsApi.decideApproval + refresh + onToast without onDecide', async () => {
    const decideApproval = vi.mocked(agentsApi.decideApproval);
    decideApproval.mockResolvedValue(undefined);
    const refresh = vi.fn();
    const onToast = vi.fn();

    render(
      <GlobalApprovalModal
        approvals={[approval({ id: 'd1', tool: 'read_file' })]}
        refresh={refresh}
        onToast={onToast}
        onOpenAgents={vi.fn()}
      />,
    );

    fireEvent.click(screen.getByRole('button', { name: 'Approve read_file' }));

    await waitFor(() => expect(decideApproval).toHaveBeenCalledWith('d1', 'approve'));
    expect(refresh).toHaveBeenCalledTimes(1);
    expect(onToast).toHaveBeenCalledWith(expect.stringContaining('Approved read_file'), 'ok');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });
});
