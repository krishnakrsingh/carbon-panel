// Pure derivation for the first-deploy onboarding checklist.
//
// The component (`OnboardingChecklist.tsx`) is responsible for loading the
// four signals; this module only maps them to ordered checklist rows so the
// progress logic is trivially unit-testable.

import type { PageId } from '../../lib/api';

export interface ChecklistState {
  /** At least one usable (active, non-revoked) MCP agent token exists. */
  hasToken: boolean;
  /** At least one deploy pipeline / app exists. */
  hasDeployment: boolean;
  /** At least one backup artifact exists. */
  hasBackup: boolean;
  /** At least one undo / recovery snapshot exists. */
  hasRecoveryPoint: boolean;
}

export type ChecklistItemId = keyof ChecklistState;

export interface ChecklistItem {
  id: ChecklistItemId;
  label: string;
  hint: string;
  done: boolean;
  /** Destination page for the row's call-to-action. */
  ctaPage: PageId;
  ctaLabel: string;
}

export const CHECKLIST_DISMISS_KEY = 'carbon.onboarding.dismissed.v1';

/**
 * Build the four fixed onboarding steps in display order. The order is the
 * operator golden path: connect an agent → deploy → protect with backups →
 * know recovery is available.
 */
export function deriveChecklist(input: ChecklistState): ChecklistItem[] {
  return [
    {
      id: 'hasToken',
      label: 'Create an agent token',
      hint: 'Mint a scoped MCP token so Claude Code, OpenCode or another agent can connect.',
      done: !!input.hasToken,
      ctaPage: 'agents',
      ctaLabel: 'Open Agents',
    },
    {
      id: 'hasDeployment',
      label: 'Deploy your first app',
      hint: 'Connect a Git repo or launch a stack from the App Store.',
      done: !!input.hasDeployment,
      ctaPage: 'deploys',
      ctaLabel: 'Open Deployments',
    },
    {
      id: 'hasBackup',
      label: 'Create a backup',
      hint: 'Snapshot files or databases before risky agent changes.',
      done: !!input.hasBackup,
      ctaPage: 'backups',
      ctaLabel: 'Open Backups',
    },
    {
      id: 'hasRecoveryPoint',
      label: 'Have a recovery point',
      hint: 'Reversible agent and operator actions are recorded in Recovery.',
      done: !!input.hasRecoveryPoint,
      ctaPage: 'recovery',
      ctaLabel: 'Open Recovery',
    },
  ];
}

/** Number of completed rows (kept as a helper so callers never re-derive it). */
export function checklistProgress(items: readonly ChecklistItem[]): { done: number; total: number } {
  const total = items.length;
  const done = items.reduce((n, item) => n + (item.done ? 1 : 0), 0);
  return { done, total };
}
