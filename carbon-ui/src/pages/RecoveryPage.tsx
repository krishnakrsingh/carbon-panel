import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  AlertTriangle,
  CheckCircle2,
  ChevronDown,
  FileText,
  History,
  Layers,
  MinusCircle,
  RefreshCw,
  RotateCcw,
  X,
} from 'lucide-react';
import { errMsg, fmtTime } from '../lib/api';
import { navigateToPage } from '../app/router';
import { Badge, Button, ConfirmDialog, EmptyState, Modal, PageHeader } from '../components/UI';
import {
  agentsApi,
  type McpUndoRestoreResult,
  type McpUndoSnapshot,
  type UndoStepDescriptor,
} from '../features/agents/api';
import { describeStep } from '../features/agents/undoSteps';

/** Relative time ("3 minutes ago"); falls back to an absolute timestamp. */
export function timeAgo(epoch?: number): string {
  if (!epoch || epoch <= 0) return 'unknown time';
  const thenMs = epoch * 1000;
  const diffSec = Math.round((Date.now() - thenMs) / 1000);
  if (diffSec < 0) return fmtTime(epoch);
  if (diffSec < 45) return 'just now';
  const minutes = Math.floor(diffSec / 60);
  if (minutes < 60) return `${minutes} minute${minutes === 1 ? '' : 's'} ago`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `${hours} hour${hours === 1 ? '' : 's'} ago`;
  const days = Math.floor(hours / 24);
  if (days < 30) return `${days} day${days === 1 ? '' : 's'} ago`;
  const months = Math.floor(days / 30);
  if (months < 12) return `${months} month${months === 1 ? '' : 's'} ago`;
  const years = Math.floor(days / 365);
  return `${years} year${years === 1 ? '' : 's'} ago`;
}

interface KindMeta {
  label: string;
  Icon: React.ComponentType<{ className?: string }>;
  iconClass: string;
  badgeTone: 'neutral' | 'ok' | 'blue' | 'warn' | 'err';
}

function kindMeta(kind?: string): KindMeta {
  switch (kind) {
    case 'composite':
      return {
        label: 'Composite action',
        Icon: Layers,
        iconClass: 'border-[#d3e5ff] bg-[#f0f7ff] text-[#0761d1]',
        badgeTone: 'blue',
      };
    case 'file':
      return {
        label: 'File edit',
        Icon: FileText,
        iconClass: 'border-[#ebebeb] bg-[#fafafa] text-[#666]',
        badgeTone: 'neutral',
      };
    case 'deploy_rollback':
      return {
        label: 'Deploy rollback',
        Icon: RotateCcw,
        iconClass: 'border-[#fde68a] bg-[#fffbeb] text-[#b45309]',
        badgeTone: 'warn',
      };
    case 'site_remove':
      return {
        label: 'Site removal',
        Icon: History,
        iconClass: 'border-[#fde68a] bg-[#fffbeb] text-[#b45309]',
        badgeTone: 'warn',
      };
    case 'backup_policy_remove':
      return {
        label: 'Backup policy removal',
        Icon: History,
        iconClass: 'border-[#fde68a] bg-[#fffbeb] text-[#b45309]',
        badgeTone: 'warn',
      };
    default:
      return {
        label: kind ? kind.replace(/_/g, ' ') : 'Recorded action',
        Icon: History,
        iconClass: 'border-[#ebebeb] bg-[#fafafa] text-[#8f8f8f]',
        badgeTone: 'neutral',
      };
  }
}

function openAgentsPage(): void {
  navigateToPage('agents');
  window.dispatchEvent(new PopStateEvent('popstate'));
}

function SnapshotCard({
  snapshot,
  expanded,
  onToggleSteps,
  onRestore,
}: {
  snapshot: McpUndoSnapshot;
  expanded: boolean;
  onToggleSteps: (id: string) => void;
  onRestore: (snapshot: McpUndoSnapshot) => void;
}) {
  const meta = kindMeta(snapshot.kind);
  const Icon = meta.Icon;
  const steps: UndoStepDescriptor[] = Array.isArray(snapshot.steps) ? snapshot.steps : [];
  const stepCount = typeof snapshot.steps_count === 'number' ? snapshot.steps_count : steps.length;
  const title = snapshot.summary?.trim() || snapshot.tool || 'Recorded action';
  const stepsId = `recovery-steps-${snapshot.id}`;

  return (
    <article
      data-testid="recovery-card"
      data-snapshot-id={snapshot.id}
      className="rounded-[10px] border border-[#ebebeb] bg-white p-4 shadow-[0_1px_1px_rgba(0,0,0,0.03)]"
    >
      <div className="flex items-start gap-3">
        <span
          className={`flex h-9 w-9 shrink-0 items-center justify-center rounded-[9px] border ${meta.iconClass}`}
          aria-hidden="true"
        >
          <Icon className="h-[18px] w-[18px]" />
        </span>

        <div className="min-w-0 flex-1">
          <div className="flex flex-wrap items-center gap-1.5">
            <h3 className="min-w-0 flex-1 truncate text-[13.5px] font-semibold tracking-[-0.01em] text-[#171717]" title={title}>
              {title}
            </h3>
            <Badge tone={meta.badgeTone}>{meta.label}</Badge>
            {snapshot.fidelity && (
              <Badge
                tone={
                  snapshot.fidelity === 'complete'
                    ? 'ok'
                    : snapshot.fidelity === 'irreversible'
                      ? 'err'
                      : 'warn'
                }
              >
                {snapshot.fidelity === 'complete'
                  ? 'Complete rollback'
                  : snapshot.fidelity === 'irreversible'
                    ? 'Irreversible'
                    : 'Partial rollback'}
              </Badge>
            )}
          </div>
          <div className="mt-0.5 min-w-0">
            <span
              className="block truncate font-mono text-[11.5px] text-[#666]"
              title={snapshot.target_path}
            >
              {snapshot.target_path}
            </span>
          </div>
          <div className="mt-1 flex flex-wrap items-center gap-x-2.5 gap-y-1 text-[11px] text-[#a1a1a1]">
            <span title={snapshot.created_epoch ? fmtTime(snapshot.created_epoch) : undefined}>
              {timeAgo(snapshot.created_epoch)}
            </span>
            {snapshot.tool && (
              <span className="font-mono">
                via <span className="text-[#8f8f8f]">{snapshot.tool}</span>
              </span>
            )}
            {stepCount > 0 && (
              <span className="inline-flex items-center rounded-full border border-[#ebebeb] bg-[#fafafa] px-1.5 py-px font-mono text-[10px] font-medium text-[#666]">
                {stepCount} step{stepCount === 1 ? '' : 's'}
              </span>
            )}
          </div>
        </div>

        <Button
          size="sm"
          variant="primary"
          className="shrink-0"
          aria-label={`Restore or undo: ${title}`}
          onClick={() => onRestore(snapshot)}
        >
          <RotateCcw className="h-3.5 w-3.5" />
          Restore
        </Button>
      </div>

      {stepCount > 0 && (
        <div className="mt-3 border-t border-[#f5f5f5] pt-2">
          <button
            type="button"
            onClick={() => onToggleSteps(snapshot.id)}
            aria-expanded={expanded}
            aria-controls={stepsId}
            className="flex w-full items-center gap-1.5 rounded-[6px] px-1 py-1 text-left text-[12px] font-semibold text-[#4d4d4d] transition-colors hover:bg-[#fafafa] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[#0070f3]"
          >
            <ChevronDown
              className={`h-3.5 w-3.5 shrink-0 text-[#a1a1a1] transition-transform ${expanded ? '' : '-rotate-90'}`}
              aria-hidden="true"
            />
            What will be reverted ({stepCount})
          </button>
          {expanded && (
            <div id={stepsId} className="px-1 pb-1">
              <p className="mt-1 text-[11px] leading-snug text-[#a1a1a1]">
                Steps are stored in execution order; rollback replays them in{' '}
                <strong className="font-semibold text-[#8f8f8f]">reverse order</strong>.
              </p>
              {steps.length > 0 ? (
                <ol className="mt-1.5 space-y-1">
                  {steps.map((step, i) => (
                    <li
                      key={`${snapshot.id}-step-${i}`}
                      className="flex items-start gap-2 rounded-[7px] border border-[#f5f5f5] bg-[#fafafa] px-2.5 py-1.5"
                    >
                      <span className="mt-px shrink-0 font-mono text-[10px] font-semibold text-[#b0b0b0]">
                        {i + 1}.
                      </span>
                      <span className="text-[12px] leading-snug text-[#333]">{describeStep(step)}</span>
                    </li>
                  ))}
                </ol>
              ) : (
                <p className="mt-1.5 rounded-[7px] bg-[#fafafa] px-2.5 py-1.5 text-[11.5px] text-[#8f8f8f]">
                  {stepCount} recorded step{stepCount === 1 ? '' : 's'} — detailed descriptors are
                  unavailable for this older snapshot.
                </p>
              )}
            </div>
          )}
        </div>
      )}
    </article>
  );
}

export function RecoveryPage({
  toast,
}: {
  toast?: (message: string, kind?: 'ok' | 'err' | 'warn') => void;
} = {}) {
  const notify = useCallback(
    (message: string, kind: 'ok' | 'err' | 'warn' = 'ok') => {
      try {
        toast?.(message, kind);
      } catch {
        /* toasts are best-effort */
      }
    },
    [toast],
  );

  const [snapshots, setSnapshots] = useState<McpUndoSnapshot[]>([]);
  const [initialLoading, setInitialLoading] = useState(true);
  const [refreshing, setRefreshing] = useState(false);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [expandedIds, setExpandedIds] = useState<ReadonlySet<string>>(() => new Set());
  const [confirmTarget, setConfirmTarget] = useState<McpUndoSnapshot | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [result, setResult] = useState<{
    snapshot: McpUndoSnapshot;
    result: McpUndoRestoreResult;
  } | null>(null);

  const restoringRef = useRef(false);

  const load = useCallback(async (mode: 'initial' | 'refresh' = 'refresh') => {
    if (mode === 'initial') setInitialLoading(true);
    else setRefreshing(true);
    setLoadError(null);
    try {
      const data = await agentsApi.listUndos();
      setSnapshots(Array.isArray(data) ? data : []);
    } catch (e) {
      setLoadError(errMsg(e, 'Could not load recovery points.'));
    } finally {
      setInitialLoading(false);
      setRefreshing(false);
    }
  }, []);

  useEffect(() => {
    void load('initial');
  }, [load]);

  // Server already returns newest-first, but sort defensively in case of
  // equal/missing epochs or older servers.
  const sorted = useMemo(
    () =>
      snapshots
        .slice()
        .sort((a, b) => (b.created_epoch || 0) - (a.created_epoch || 0)),
    [snapshots],
  );

  const toggleSteps = useCallback((id: string) => {
    setExpandedIds((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  }, []);

  const handleConfirmRestore = useCallback(async () => {
    const target = confirmTarget;
    if (!target || restoringRef.current) return;
    restoringRef.current = true;
    setActionError(null);
    try {
      const res = await agentsApi.restoreUndo(target.id);
      const normalized: McpUndoRestoreResult = {
        status: res?.status || 'restored',
        path: res?.path || target.target_path,
        actions: Array.isArray(res?.actions) ? res.actions : [],
      };
      setResult({ snapshot: target, result: normalized });
      notify(`Recovery complete for ${target.summary?.trim() || target.target_path}`, 'ok');
      // Refresh the list in the background; the restored entry is retained by
      // the server and stays available for another rollback attempt.
      void load('refresh');
    } catch (e) {
      const message = errMsg(e, 'Restore failed. The recovery point was kept so you can retry.');
      setActionError(message);
      notify(message, 'err');
    } finally {
      restoringRef.current = false;
    }
  }, [confirmTarget, load, notify]);

  const confirmName = confirmTarget?.summary?.trim() || confirmTarget?.tool || confirmTarget?.target_path || 'this action';

  return (
    <div>
      <PageHeader
        title="Recovery"
        subtitle="Recovery points record reversible agent and operator actions. Restoring replays the recorded steps in reverse to undo them — some steps restart or reload services and containers."
        actions={
          <Button
            size="sm"
            onClick={() => void load('refresh')}
            disabled={refreshing || initialLoading}
            aria-label="Refresh recovery points"
          >
            <RefreshCw className={`h-3.5 w-3.5 ${refreshing ? 'animate-spin' : ''}`} />
            Refresh
          </Button>
        }
      />

      {actionError && (
        <div
          role="alert"
          className="mb-3 flex items-start gap-2.5 rounded-[9px] border border-[#fbd5d5] bg-[#fff5f5] px-3.5 py-2.5 text-[12.5px] text-[#991b1b]"
        >
          <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0" aria-hidden="true" />
          <div className="min-w-0 flex-1">
            <div className="font-semibold">Restore failed</div>
            <div className="mt-0.5 break-words">{actionError}</div>
            <div className="mt-1 text-[11.5px] text-[#b91c1c]">
              The recovery point was kept — open it and try Restore again.
            </div>
          </div>
          <button
            type="button"
            onClick={() => setActionError(null)}
            aria-label="Dismiss error message"
            className="shrink-0 rounded-[5px] p-1 text-[#c50000] hover:bg-[#ffe8e8]"
          >
            <X className="h-4 w-4" />
          </button>
        </div>
      )}

      {initialLoading ? (
        <div className="space-y-3" aria-busy="true" aria-label="Loading recovery points">
          {[0, 1, 2].map((i) => (
            <div
              key={i}
              className="h-28 animate-pulse rounded-[10px] border border-[#ebebeb] bg-white"
            />
          ))}
        </div>
      ) : loadError && sorted.length === 0 ? (
        <div className="rounded-[10px] border border-[#fbd5d5] bg-[#fff5f5] px-6 py-10 text-center">
          <AlertTriangle className="mx-auto h-6 w-6 text-[#c50000]" aria-hidden="true" />
          <h2 className="mt-2 text-[14px] font-semibold text-[#991b1b]">
            Couldn&apos;t load recovery points
          </h2>
          <p className="mx-auto mt-1 max-w-md text-[12.5px] leading-relaxed text-[#b91c1c]">
            {loadError}
          </p>
          <Button variant="danger" className="mt-4" onClick={() => void load('initial')}>
            <RefreshCw className="h-3.5 w-3.5" />
            Retry
          </Button>
        </div>
      ) : sorted.length === 0 ? (
        <div className="rounded-[10px] border border-[#ebebeb] bg-white shadow-[0_1px_1px_rgba(0,0,0,0.03)]">
          <EmptyState
            icon={<History className="h-5 w-5" />}
            title="No recovery points yet"
            desc="When an agent edits files, launches apps, changes sites or manages backups, Carbon records the steps needed to undo them. Those snapshots will appear here."
            action={
              <Button variant="primary" onClick={openAgentsPage}>
                Open Agents
              </Button>
            }
          />
        </div>
      ) : (
        <div className="space-y-3">
          {sorted.map((snapshot) => (
            <SnapshotCard
              key={snapshot.id}
              snapshot={snapshot}
              expanded={expandedIds.has(snapshot.id)}
              onToggleSteps={toggleSteps}
              onRestore={setConfirmTarget}
            />
          ))}
        </div>
      )}

      <ConfirmDialog
        open={confirmTarget !== null}
        title="Restore this recovery point?"
        confirmLabel="Restore"
        danger
        onConfirm={handleConfirmRestore}
        onClose={() => setConfirmTarget(null)}
        message={`This replays the recorded steps for “${confirmName}” in REVERSE order. It may delete files, sites, containers or volumes, restore databases/configs, and restart or reload Nginx, Docker or other services. The operation cannot be interrupted. Continue only if you understand the changes.`}
      />

      <Modal
        open={result !== null}
        title="Restore complete"
        onClose={() => setResult(null)}
        footer={
          <Button variant="primary" onClick={() => setResult(null)}>
            Done
          </Button>
        }
      >
        {result && (
          <div>
            <div className="flex flex-wrap items-center gap-2">
              <Badge tone="ok">{result.result.status || 'restored'}</Badge>
              <span className="min-w-0 flex-1 truncate font-mono text-[12px] text-[#4d4d4d]" title={result.result.path}>
                {result.result.path}
              </span>
            </div>
            <p className="mt-3 mb-1.5 font-mono text-[10px] font-semibold uppercase tracking-[0.06em] text-[#a1a1a1]">
              Actions performed ({result.result.actions.length})
            </p>
            {result.result.actions.length === 0 ? (
              <p className="rounded-[8px] border border-[#ebebeb] bg-[#fafafa] px-3 py-2.5 text-[12.5px] text-[#8f8f8f]">
                The server reported no action lines. The restore request completed successfully.
              </p>
            ) : (
              <ul className="max-h-[50vh] space-y-1.5 overflow-y-auto pr-1">
                {result.result.actions.map((line, i) => {
                  const skipped = /skip|already absent|invalid|no longer exists|not supported|not empty/i.test(
                    line,
                  );
                  return (
                    <li
                      key={`action-${i}`}
                      className={`flex items-start gap-2 rounded-[8px] border px-2.5 py-1.5 ${
                        skipped
                          ? 'border-[#fde68a] bg-[#fffbeb]'
                          : 'border-[#d1fae5] bg-[#f4fdf8]'
                      }`}
                    >
                      {skipped ? (
                        <MinusCircle className="mt-px h-4 w-4 shrink-0 text-[#b45309]" aria-hidden="true" />
                      ) : (
                        <CheckCircle2 className="mt-px h-4 w-4 shrink-0 text-[#059669]" aria-hidden="true" />
                      )}
                      <span className="break-words font-mono text-[11.5px] leading-relaxed text-[#333]">
                        {line}
                      </span>
                    </li>
                  );
                })}
              </ul>
            )}
          </div>
        )}
      </Modal>
    </div>
  );
}
