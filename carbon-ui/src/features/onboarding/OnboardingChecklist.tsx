import { useEffect, useState } from 'react';
import { ArrowRight, CheckCircle2, Circle, X } from 'lucide-react';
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
  // App.tsx listens for popstate and re-reads the route.
  window.dispatchEvent(new PopStateEvent('popstate'));
}

/**
 * First-deploy checklist for the Overview page. Every data source is loaded
 * with allSettled and defaults to false on failure, so the dashboard is never
 * blocked by a missing endpoint.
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
      /* private mode / disabled storage: dismissal still applies for this visit */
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
        className="mb-4 flex items-center gap-3 rounded-[10px] border border-[#a7f3d0] bg-[#f4fdf8] px-4 py-3 shadow-[0_1px_1px_rgba(0,0,0,0.03)]"
      >
        <CheckCircle2 className="h-5 w-5 shrink-0 text-[#059669]" aria-hidden="true" />
        <div className="min-w-0 flex-1">
          <div className="text-[13.5px] font-semibold text-[#065f46]">
            Safety baseline complete — {done} of {total}
          </div>
          <p className="mt-0.5 text-[12px] leading-snug text-[#047857]">
            An agent token, deployment, backup and recovery point are in place. New reversible
            actions will keep appearing in Recovery.
          </p>
        </div>
        <button
          type="button"
          onClick={dismiss}
          aria-label="Dismiss completion summary"
          className="shrink-0 rounded-[6px] p-1.5 text-[#059669] transition-colors hover:bg-[#d1fae5] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[#059669]"
        >
          <X className="h-4 w-4" />
        </button>
      </section>
    );
  }

  return (
    <section
      aria-label="Getting started checklist"
      className="mb-4 rounded-[10px] border border-[#ebebeb] bg-white p-4 shadow-[0_1px_1px_rgba(0,0,0,0.03)]"
    >
      <div className="flex items-start justify-between gap-3">
        <div className="min-w-0">
          <h2 className="text-[14px] font-semibold tracking-[-0.01em] text-[#171717]">
            Getting started
          </h2>
          <p className="mt-0.5 text-[12px] text-[#8f8f8f]">
            {done} of {total} complete — connect an agent, deploy, then protect and recover.
          </p>
        </div>
        <button
          type="button"
          onClick={dismiss}
          aria-label="Dismiss getting started checklist"
          className="shrink-0 rounded-[6px] p-1.5 text-[#8f8f8f] transition-colors hover:bg-[#f2f2f2] hover:text-[#171717] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[#0070f3]"
        >
          <X className="h-4 w-4" />
        </button>
      </div>

      <div
        className="mt-3 h-1.5 w-full overflow-hidden rounded-full bg-[#f0f0f0]"
        role="progressbar"
        aria-valuenow={done}
        aria-valuemin={0}
        aria-valuemax={total}
        aria-label={`Checklist progress: ${done} of ${total} complete`}
      >
        <div
          className="h-full rounded-full bg-[#0070f3] transition-[width] duration-300"
          style={{ width: `${progressPct}%` }}
        />
      </div>

      <ul className="mt-3 grid grid-cols-1 gap-2 md:grid-cols-2">
        {items.map((item) => (
          <li
            key={item.id}
            className="flex items-start gap-2.5 rounded-[8px] border border-[#f0f0f0] bg-[#fcfcfc] p-2.5"
          >
            {item.done ? (
              <CheckCircle2
                className="mt-0.5 h-[18px] w-[18px] shrink-0 text-[#059669]"
                aria-hidden="true"
              />
            ) : (
              <Circle className="mt-0.5 h-[18px] w-[18px] shrink-0 text-[#d4d4d4]" aria-hidden="true" />
            )}
            <div className="min-w-0 flex-1">
              <div
                className={`text-[12.5px] font-semibold leading-snug ${
                  item.done ? 'text-[#666]' : 'text-[#171717]'
                }`}
              >
                {item.label}
                {item.done && (
                  <span className="ml-1.5 font-mono text-[10px] font-medium uppercase tracking-wide text-[#059669]">
                    done
                  </span>
                )}
              </div>
              <p className="mt-0.5 text-[11.5px] leading-snug text-[#8f8f8f]">{item.hint}</p>
              <button
                type="button"
                onClick={() => navigate(item.ctaPage)}
                className="mt-1.5 inline-flex items-center gap-1 rounded-[4px] text-[11.5px] font-semibold text-[#0070f3] transition-colors hover:text-[#0051c2] hover:underline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[#0070f3]"
              >
                {item.ctaLabel}
                <ArrowRight className="h-3 w-3" aria-hidden="true" />
              </button>
            </div>
          </li>
        ))}
      </ul>
    </section>
  );
}
