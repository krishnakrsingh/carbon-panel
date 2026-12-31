import { useEffect, useState } from 'react';
import { ArrowUpRight, CheckCircle2, Circle, X } from 'lucide-react';
import { navigateToPage } from '../../app/router';
import type { PageId } from '../../lib/api';
import { agentsApi } from '../agents/api';
import { deploysApi } from '../deploys/api';
import { backupsApi } from '../backups/api';
import {
  CHECKLIST_DISMISS_KEY,
  checklistProgress,
  deriveChecklist,
  type ChecklistState,
} from './checklist';

const EMPTY_STATE: ChecklistState = {
  hasToken: false,
  hasDeployment: false,
  hasBackup: false,
  hasRecoveryPoint: false,
};

function readDismissed(): boolean {
  try {
    return window.localStorage.getItem(CHECKLIST_DISMISS_KEY) === '1';
  } catch {
    return false;
  }
}

function navigate(page: PageId): void {
  navigateToPage(page);
  window.dispatchEvent(new PopStateEvent('popstate'));
}

/**
 * Compact, borderless onboarding strip for the Home page.
 * Renders as one calm tonal surface instead of a giant white card stack.
 */
export function OnboardingChecklist() {
  const [state, setState] = useState<ChecklistState>(EMPTY_STATE);
  const [dismissed, setDismissed] = useState<boolean>(readDismissed);

  useEffect(() => {
    let cancelled = false;
    async function load(): Promise<void> {
      const [tokensResult, deploysResult, backupsResult, undosResult] = await Promise.allSettled([
        agentsApi.listTokens(),
        deploysApi.list(),
        backupsApi.list(),
        agentsApi.listUndos(),
      ]);
      if (cancelled) return;

      const tokens =
        tokensResult.status === 'fulfilled' && Array.isArray(tokensResult.value)
          ? tokensResult.value
          : [];
      const deployments =
        deploysResult.status === 'fulfilled' && Array.isArray(deploysResult.value)
          ? deploysResult.value
          : [];
      const backups =
        backupsResult.status === 'fulfilled' && Array.isArray(backupsResult.value)
          ? backupsResult.value
          : [];
      const undos =
        undosResult.status === 'fulfilled' && Array.isArray(undosResult.value)
          ? undosResult.value
          : [];

      setState({
        hasToken: tokens.some((t) => t.active && !t.revoked),
        hasDeployment: deployments.length > 0,
        hasBackup: backups.length > 0,
        hasRecoveryPoint: undos.length > 0,
      });
    }
    void load();
    return () => {
      cancelled = true;
    };
  }, []);

  const dismiss = (): void => {
    setDismissed(true);
    try {
      window.localStorage.setItem(CHECKLIST_DISMISS_KEY, '1');
    } catch {
      /* private mode / disabled storage */
    }
  };

  if (dismissed) return null;

  const items = deriveChecklist(state);
  const { done, total } = checklistProgress(items);
  const allDone = done === total;
  const progressPct = total > 0 ? Math.round((done / total) * 100) : 0;

  if (allDone) {
    return (
      <section
        aria-label="Onboarding complete"
        className="flex items-center gap-3 rounded-xl bg-ok-subtle px-4 py-3"
      >
        <CheckCircle2 className="h-4 w-4 shrink-0 text-ok" aria-hidden="true" />
        <div className="min-w-0 flex-1 text-[12.5px] text-ok">
          <span className="font-semibold">Setup complete</span> — agent token, deployment, backup, and recovery snapshot are ready.
        </div>
        <button
          type="button"
          onClick={dismiss}
          aria-label="Dismiss completion summary"
          className="rounded-md p-1 text-ok transition-colors hover:bg-surface-hover"
        >
          <X className="h-3.5 w-3.5" />
        </button>
      </section>
    );
  }

  return (
    <section
      aria-label="Getting started checklist"
      className="rounded-xl bg-surface px-4 py-3.5"
    >
      <div className="flex items-center justify-between gap-3">
        <div className="flex min-w-0 items-center gap-3">
          <span className="text-[12.5px] font-semibold text-fg">Setup</span>
          <span className="font-mono text-[11px] text-fg-muted tabular-nums">
            {done}/{total}
          </span>
          <div
            className="hidden h-1 w-28 overflow-hidden rounded-full bg-surface-active sm:block"
            role="progressbar"
            aria-valuenow={done}
            aria-valuemin={0}
            aria-valuemax={total}
            aria-label={`Checklist progress: ${done} of ${total} complete`}
          >
            <div
              className="h-full rounded-full bg-accent transition-[width] duration-300"
              style={{ width: `${progressPct}%` }}
            />
          </div>
        </div>
        <button
          type="button"
          onClick={dismiss}
          aria-label="Dismiss getting started checklist"
          className="rounded-md p-1 text-fg-muted transition-colors hover:bg-surface-hover hover:text-fg"
        >
          <X className="h-3.5 w-3.5" />
        </button>
      </div>

      <div className="mt-3 grid grid-cols-1 gap-1.5 sm:grid-cols-2 lg:grid-cols-4">
        {items.map((item) => (
          <button
            key={item.id}
            type="button"
            onClick={() => navigate(item.ctaPage)}
            className="group flex items-center justify-between gap-2 rounded-lg bg-surface-muted px-3 py-2 text-left transition-colors hover:bg-surface-hover"
          >
            <span className="flex min-w-0 items-center gap-2">
              {item.done ? (
                <CheckCircle2 className="h-3.5 w-3.5 shrink-0 text-ok" aria-hidden="true" />
              ) : (
                <Circle className="h-3.5 w-3.5 shrink-0 text-fg-faint" aria-hidden="true" />
              )}
              <span
                className={`truncate text-[12px] font-medium ${
                  item.done ? 'text-fg-muted line-through' : 'text-fg'
                }`}
              >
                {item.label}
              </span>
            </span>
            {!item.done && (
              <ArrowUpRight className="h-3.5 w-3.5 shrink-0 text-fg-faint transition-colors group-hover:text-fg" />
            )}
          </button>
        ))}
      </div>
    </section>
  );
}
