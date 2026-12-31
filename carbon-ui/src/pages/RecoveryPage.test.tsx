// @vitest-environment jsdom
import '@testing-library/jest-dom/vitest';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';

// Mock the agents API before importing the page.
vi.mock('../features/agents/api', () => ({
  agentsApi: {
    listUndos: vi.fn(),
    restoreUndo: vi.fn(),
  },
}));

// Keep navigation assertions isolated from the real history router.
vi.mock('../app/router', () => ({
  navigateToPage: vi.fn(),
}));

import { RecoveryPage } from './RecoveryPage';
import { agentsApi } from '../features/agents/api';
import { navigateToPage } from '../app/router';
import type { McpUndoSnapshot } from '../features/agents/api';

const listUndosMock = vi.mocked(agentsApi.listUndos);
const restoreUndoMock = vi.mocked(agentsApi.restoreUndo);
const navigateMock = vi.mocked(navigateToPage);
const toastMock = vi.fn();

const SNAPSHOTS: McpUndoSnapshot[] = [
  {
    id: 'u1',
    kind: 'composite',
    tool: 'launch_app',
    target_path: 'shop.example.com',
    summary: 'Launched shop.example.com',
    created_epoch: 1_700_000_000,
    steps_count: 2,
    steps: [
      { type: 'remove_file', path: '/srv/shop/.env' },
      { type: 'remove_container', id: 'shop_web_1' },
    ],
  },
  {
    id: 'u2',
    kind: 'file',
    tool: 'write_file',
    target_path: '/etc/nginx/nginx.conf',
    summary: 'Restore file /etc/nginx/nginx.conf',
    created_epoch: 1_699_000_000,
    steps_count: 0,
    steps: [],
  },
];

beforeEach(() => {
  listUndosMock.mockResolvedValue(SNAPSHOTS);
  restoreUndoMock.mockResolvedValue({
    status: 'restored',
    path: 'shop.example.com',
    actions: ['removed created file /srv/shop/.env', 'removed container shop_web_1'],
  });
});

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

describe('RecoveryPage', () => {
  it('renders snapshots newest-first with kind, path, time and step count', async () => {
    render(<RecoveryPage toast={toastMock} />);

    expect(await screen.findByText('Launched shop.example.com')).toBeInTheDocument();
    expect(screen.getByText('/etc/nginx/nginx.conf')).toBeInTheDocument();
    expect(screen.getByText('Composite action')).toBeInTheDocument();
    expect(screen.getByText('File edit')).toBeInTheDocument();
    expect(screen.getByText('2 steps')).toBeInTheDocument();
    // Newest snapshot (u1) is the first card.
    const cards = screen.getAllByTestId('recovery-card');
    expect(cards[0]).toHaveAttribute('data-snapshot-id', 'u1');
  });

  it('expands the step preview and describes every recorded step', async () => {
    render(<RecoveryPage toast={toastMock} />);
    await screen.findByText('Launched shop.example.com');

    expect(screen.queryByText('Delete file /srv/shop/.env')).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: /What will be reverted \(2\)/i }));

    expect(await screen.findByText('Delete file /srv/shop/.env')).toBeInTheDocument();
    expect(screen.getByText('Remove container shop_web_1')).toBeInTheDocument();
    // Reverse-order warning is shown.
    expect(screen.getByText(/reverse order/i)).toBeInTheDocument();
  });

  it('opens the confirm dialog, restores, and lists returned actions', async () => {
    render(<RecoveryPage toast={toastMock} />);
    await screen.findByText('Launched shop.example.com');

    fireEvent.click(
      screen.getByRole('button', { name: /Restore or undo: Launched shop\.example\.com/i }),
    );

    // Confirm dialog warns about reverse execution and service restarts.
    const confirmDialog = await screen.findByRole('dialog');
    const confirmButton = within(confirmDialog).getByRole('button', { name: 'Restore' });
    expect(within(confirmDialog).getByText(/REVERSE order/i)).toBeInTheDocument();
    expect(within(confirmDialog).getByText(/restart or reload/i)).toBeInTheDocument();

    fireEvent.click(confirmButton);

    expect(restoreUndoMock).toHaveBeenCalledWith('u1');
    await waitFor(() =>
      expect(toastMock).toHaveBeenCalledWith(expect.stringContaining('Recovery complete'), 'ok'),
    );
    const resultHeading = await screen.findByText('Restore complete');
    const resultDialog = resultHeading.closest('[role="dialog"]') as HTMLElement | null;
    expect(resultDialog).not.toBeNull();
    const result = within(resultDialog as HTMLElement);
    expect(result.getByText('removed created file /srv/shop/.env')).toBeInTheDocument();
    expect(result.getByText('removed container shop_web_1')).toBeInTheDocument();
    expect(result.getByText('shop.example.com')).toBeInTheDocument();

    // Done closes the result modal.
    fireEvent.click(result.getByRole('button', { name: 'Done' }));
    await waitFor(() => expect(screen.queryByText('Restore complete')).not.toBeInTheDocument());
  });

  it('keeps the snapshot and shows an error when restore fails', async () => {
    restoreUndoMock.mockRejectedValueOnce(new Error('container engine unavailable'));
    render(<RecoveryPage toast={toastMock} />);
    await screen.findByText('Launched shop.example.com');

    fireEvent.click(
      screen.getByRole('button', { name: /Restore or undo: Launched shop\.example\.com/i }),
    );
    fireEvent.click(await screen.findByRole('button', { name: 'Restore' }));

    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent('container engine unavailable');
    await waitFor(() =>
      expect(toastMock).toHaveBeenCalledWith(
        expect.stringContaining('container engine unavailable'),
        'err',
      ),
    );
    // Snapshot remains available for retry.
    expect(screen.getByText('Launched shop.example.com')).toBeInTheDocument();
    expect(
      screen.getByRole('button', { name: /Restore or undo: Launched shop\.example\.com/i }),
    ).toBeInTheDocument();
  });

  it('shows the empty state and routes to Agents via its CTA', async () => {
    listUndosMock.mockResolvedValueOnce([]);
    render(<RecoveryPage toast={toastMock} />);

    expect(await screen.findByText('No recovery points yet')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Open Agents' }));
    expect(navigateMock).toHaveBeenCalledWith('agents');
  });

  it('shows an error state with retry when the list fails', async () => {
    listUndosMock.mockRejectedValueOnce(new Error('boom'));
    render(<RecoveryPage toast={toastMock} />);

    expect(await screen.findByText("Couldn't load recovery points")).toBeInTheDocument();
    expect(screen.getByText('boom')).toBeInTheDocument();

    // Retry triggers another list call.
    listUndosMock.mockResolvedValueOnce(SNAPSHOTS);
    fireEvent.click(screen.getByRole('button', { name: /Retry/i }));
    expect(await screen.findByText('Launched shop.example.com')).toBeInTheDocument();
  });
});
