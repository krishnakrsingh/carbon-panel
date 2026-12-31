// @vitest-environment jsdom
import '@testing-library/jest-dom/vitest';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen } from '@testing-library/react';

vi.mock('../features/observability/api', () => ({
  observabilityApi: {
    getProfile: vi.fn(),
    dismissOnboarding: vi.fn(),
    listActivity: vi.fn(),
    listDeploys: vi.fn(),
    listSites: vi.fn(),
    listContainers: vi.fn(),
    listServices: vi.fn(),
    listTopProcesses: vi.fn(),
    getTelemetryHistory: vi.fn(),
  },
}));

vi.mock('../features/agents/api', () => ({
  agentsApi: {
    listTokens: vi.fn(),
    listUndos: vi.fn(),
  },
}));

vi.mock('../features/backups/api', () => ({
  backupsApi: {
    list: vi.fn(),
  },
}));

vi.mock('../features/onboarding/OnboardingChecklist', () => ({
  OnboardingChecklist: () => null,
}));

import { OverviewPage } from './OverviewPage';
import { observabilityApi } from '../features/observability/api';
import { agentsApi } from '../features/agents/api';
import { backupsApi } from '../features/backups/api';

describe('OverviewPage (Home)', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    vi.mocked(observabilityApi.listActivity).mockResolvedValue([
      {
        ts: 1_700_000_000,
        action: 'mcp.denied',
        detail: 'blocked rm -rf /',
        status: 'err',
        actor: 'codex',
      },
    ]);
    vi.mocked(observabilityApi.listDeploys).mockResolvedValue([{ id: 'p1' }]);
    vi.mocked(observabilityApi.listSites).mockResolvedValue({ sites: [{ id: 's1' }] });
    vi.mocked(observabilityApi.listContainers).mockResolvedValue([{ State: 'running' }, { State: 'exited' }]);
    vi.mocked(observabilityApi.listServices).mockResolvedValue([{ name: 'nginx', active: 'active' }]);
    vi.mocked(observabilityApi.listTopProcesses).mockResolvedValue({
      processes: [{ pid: 42, comm: 'node', user: 'app', cpu: 12.5, rss_kb: 128000 }],
    });
    vi.mocked(backupsApi.list).mockResolvedValue([{ name: 'b1' }] as never);
    vi.mocked(agentsApi.listTokens).mockResolvedValue([
      {
        id: 't1',
        name: 'codex',
        display: 'cbn_...',
        scopes: ['read', 'deploy'],
        created_epoch: 1_700_000_000,
        last_used_epoch: 1_700_000_100,
        expires_epoch: null,
        revoked: false,
        active: true,
      },
    ]);
    vi.mocked(agentsApi.listUndos).mockResolvedValue([
      {
        id: 'u1',
        kind: 'composite',
        tool: 'launch_app',
        target_path: 'shop.example.com',
        summary: 'Launched shop.example.com',
        created_epoch: 1_700_000_000,
      },
    ]);
  });

  afterEach(() => {
    cleanup();
  });

  it('renders telemetry, fleet counters, processes, services, pending approval, audit, and recovery', async () => {
    const onJump = vi.fn();

    render(
      <OverviewPage
        telemetry={{
          hostname: 'prod-01',
          os_name: 'Ubuntu 24.04',
          kernel: '6.8',
          arch: 'x86_64',
          uptime_secs: 3600,
          load: { one: 0.42, five: 0.35, fifteen: 0.28 },
          cpu_percent: 23.4,
          cpu_cores: 4,
          memory: { total_kb: 8_000_000, available_kb: 4_000_000, used_kb: 4_000_000, swap_total_kb: 0, swap_free_kb: 0 },
          disks: [{ mount: '/', total_bytes: 100_000_000_000, used_bytes: 40_000_000_000, free_bytes: 60_000_000_000 }],
          net_rx_bytes: 0,
          net_tx_bytes: 0,
        }}
        history={[]}
        onJump={onJump}
        pausedAll={false}
        pendingApprovals={[
          {
            id: 'a1',
            token_name: 'codex',
            tool: 'run_command',
            detail: 'docker compose restart',
            status: 'pending',
            created_epoch: 1_700_000_000,
            expires_epoch: 1_700_000_600,
          },
        ]}
      />,
    );

    expect(screen.getByText(/prod-01/)).toBeInTheDocument();
    expect(screen.getByText('23%')).toBeInTheDocument();
    expect(screen.getByText('50%')).toBeInTheDocument();
    expect(screen.getByText('40%')).toBeInTheDocument();
    expect(screen.getByText('Needs your approval')).toBeInTheDocument();
    expect(screen.getByText('run_command')).toBeInTheDocument();
    expect(await screen.findByText('mcp.denied')).toBeInTheDocument();
    expect(await screen.findByText('Launched shop.example.com')).toBeInTheDocument();
    expect(await screen.findByText('node')).toBeInTheDocument();
    expect(await screen.findByText('nginx')).toBeInTheDocument();
    expect(await screen.findByText('1/2')).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: /New Project/i }));
    expect(onJump).toHaveBeenCalledWith('deploys');
  });

  it('shows Paused clearly when agents are paused', () => {
    render(
      <OverviewPage
        telemetry={null}
        history={[]}
        onJump={vi.fn()}
        pausedAll={true}
        pendingApprovals={[]}
      />,
    );

    expect(screen.getByText('Paused')).toBeInTheDocument();
  });
});
