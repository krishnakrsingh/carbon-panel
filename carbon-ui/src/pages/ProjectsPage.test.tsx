// @vitest-environment jsdom
import '@testing-library/jest-dom/vitest';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';

vi.mock('../features/deploys/api', () => ({
  deploysApi: {
    list: vi.fn(),
    listBranches: vi.fn(),
    detect: vi.fn(),
    create: vi.fn(),
    update: vi.fn(),
    remove: vi.fn(),
    triggerAsync: vi.fn(),
    cancel: vi.fn(),
    rollback: vi.fn(),
    getDeployKey: vi.fn(),
  },
}));

vi.mock('../features/deploys/GitHubPanel', () => ({
  GitHubPanel: () => null,
}));

vi.mock('../features/deploys/githubApi', () => ({
  githubApi: {
    attachWebhook: vi.fn(),
  },
}));

import { ProjectsPage } from './ProjectsPage';
import { deploysApi, type DeployPipeline } from '../features/deploys/api';

const listMock = vi.mocked(deploysApi.list);
const toastMock = vi.fn();

const PROJECTS: DeployPipeline[] = [
  {
    id: 'p1',
    name: 'acme-web',
    repo_url: 'https://github.com/acme/web.git',
    branch: 'main',
    target_type: 'dockerfile',
    app_port: 3000,
    domain: 'acme.example.com',
    health_path: '/health',
    last_status: 'success',
    last_deploy_epoch: 1_700_000_000,
    prev_image_tag: 'acme-web:prev',
    last_log: 'build finished ok',
    history: [
      {
        status: 'success',
        commit_message: 'feat: launch landing page',
        duration_secs: 42,
        started_epoch: 1_700_000_000,
      },
    ],
  },
];

describe('ProjectsPage', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    listMock.mockResolvedValue(PROJECTS);
  });

  afterEach(() => {
    cleanup();
  });

  it('opens the tabbed project detail view and switches tabs cleanly', async () => {
    render(<ProjectsPage toast={toastMock} />);

    expect(await screen.findByText('acme-web')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Open' }));

    expect(await screen.findByRole('button', { name: /All projects/i })).toBeInTheDocument();
    expect(screen.getByRole('tab', { name: /Overview/i })).toBeInTheDocument();

    fireEvent.click(screen.getByRole('tab', { name: /Deployments/i }));
    expect(await screen.findByText('feat: launch landing page')).toBeInTheDocument();

    fireEvent.click(screen.getByRole('tab', { name: /Environment/i }));
    expect(await screen.findByText(/Encrypted at rest/i)).toBeInTheDocument();

    fireEvent.click(screen.getByRole('tab', { name: /Domains & Preview/i }));
    expect(await screen.findByText(/Primary domain/i)).toBeInTheDocument();

    fireEvent.click(screen.getByRole('tab', { name: /Settings/i }));
    expect(await screen.findByText(/Danger zone/i)).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: /All projects/i }));
    await waitFor(() => {
      expect(screen.getByRole('heading', { name: 'Projects' })).toBeInTheDocument();
    });
  });
});
