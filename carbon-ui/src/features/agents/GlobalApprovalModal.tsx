import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  Check,
  Clock,
  Loader2,
  ShieldAlert,
  X,
} from 'lucide-react';
import { errMsg, fmtTime } from '../../lib/api';
import { agentsApi, type McpApprovalRecord } from './api';
import { approvalRisk } from './approvalRisk';

export type ApprovalDecision = 'approve' | 'approve15m' | 'deny';

export interface GlobalApprovalModalProps {
  /** Full approval list from the global poller; pending items are queued. */
  approvals: McpApprovalRecord[];
  /**
   * Optional injectable decision handler (tests / custom wiring). When omitted
   * the modal calls `agentsApi.decideApproval` itself, then `refresh()` and
   * `onToast()`.
   */
  onDecide?: (record: McpApprovalRecord, decision: ApprovalDecision) => Promise<void>;
  /** Poller refresh, used by the built-in decider after a decision. */
  refresh?: () => void;
  /** Toast sink, used by the built-in decider and error reporting. */
  onToast?: (message: string, kind?: 'ok' | 'err' | 'warn') => void;
  /** Navigate to the full ApprovalsPanel on the Agents page. */
  onOpenAgents: () => void;
  /** App passes true on the agents page, where the full panel already lives. */
  hidden?: boolean;
}

const FOCUSABLE_SELECTOR =
  'a[href], button:not([disabled]), textarea, input, select, [tabindex]:not([tabindex="-1"])';

function decisionVerb(decision: ApprovalDecision, tool: string): string {
  if (decision === 'deny') return `Denied ${tool}`;
  if (decision === 'approve15m') return `Approved ${tool} for 15 minutes`;
  return `Approved ${tool}`;
}

/**
 * Global, one-at-a-time approval dialog.
 *
 * The oldest pending approval is shown first; deciding it advances the queue.
 * Escape / backdrop / X only MINIMIZE the dialog — they never deny. The
 * component is intentionally self-contained (own focus trap + mobile bottom
 * sheet styling matching `components/UI.tsx`'s Modal).
 */
export function GlobalApprovalModal({
  approvals,
  onDecide,
  refresh,
  onToast,
  onOpenAgents,
  hidden = false,
}: GlobalApprovalModalProps) {
  // Ids decided from this modal session, so the queue advances immediately
  // even before the next poll refreshes the `approvals` prop.
  const [resolvedIds, setResolvedIds] = useState<ReadonlySet<string>>(() => new Set());
  const [minimized, setMinimized] = useState(false);
  const [busy, setBusy] = useState<ApprovalDecision | null>(null);
  const [error, setError] = useState<string | null>(null);

  const dialogRef = useRef<HTMLDivElement | null>(null);
  const denyButtonRef = useRef<HTMLButtonElement | null>(null);
  const pillRef = useRef<HTMLButtonElement | null>(null);
  const inFlightRef = useRef(false);
  const lastHeadIdRef = useRef<string | null>(null);

  // Oldest pending first.
  const queue = useMemo(() => {
    return approvals
      .filter((a) => a.status === 'pending' && !resolvedIds.has(a.id))
      .slice()
      .sort((a, b) => (a.created_epoch || 0) - (b.created_epoch || 0));
  }, [approvals, resolvedIds]);

  const current = queue[0] ?? null;
  const headId = current?.id ?? null;
  const open = !hidden && current !== null && !minimized;
  const showMinimizedPill = !hidden && current !== null && minimized;

  // When a different approval becomes the head (external decision, new queue),
  // re-open a minimized dialog and clear stale errors.
  useEffect(() => {
    if (headId && headId !== lastHeadIdRef.current) {
      setMinimized(false);
      setError(null);
    }
    lastHeadIdRef.current = headId;
  }, [headId]);

  // Initial focus goes to DENY (never the primary Approve button, so a stray
  // Enter cannot approve), trap Tab inside, and lock background scroll.
  useEffect(() => {
    if (!open) return;
    const focusTimer = window.setTimeout(() => denyButtonRef.current?.focus(), 0);
    const previousOverflow = document.body.style.overflow;
    document.body.style.overflow = 'hidden';
    return () => {
      window.clearTimeout(focusTimer);
      document.body.style.overflow = previousOverflow;
    };
  }, [open, headId]);

  // After a failed decision the action button that was clicked becomes
  // enabled again but loses focus; move focus back to the safe Deny control.
  useEffect(() => {
    if (open && error && busy === null) {
      denyButtonRef.current?.focus();
    }
  }, [error, busy, open]);

  // When minimized (Esc / X), move focus to the re-entry pill so keyboard
  // users are not left on unmounted content.
  useEffect(() => {
    if (!minimized) return;
    const t = window.setTimeout(() => pillRef.current?.focus(), 0);
    return () => window.clearTimeout(t);
  }, [minimized, headId]);

  const minimize = useCallback(() => {
    if (inFlightRef.current) return; // don't hide mid-decision
    setMinimized(true);
    setError(null);
  }, []);

  const handleDecide = useCallback(
    async (decision: ApprovalDecision) => {
      const record = current;
      if (!record || inFlightRef.current) return;
      inFlightRef.current = true;
      setBusy(decision);
      setError(null);
      try {
        if (onDecide) {
          await onDecide(record, decision);
        } else {
          await agentsApi.decideApproval(record.id, decision);
          refresh?.();
          onToast?.(decisionVerb(decision, record.tool), 'ok');
        }
        setResolvedIds((prev) => {
          const next = new Set(prev);
          next.add(record.id);
          return next;
        });
      } catch (e) {
        const message = errMsg(e, 'Could not submit the approval decision.');
        setError(message);
        onToast?.(message, 'err');
      } finally {
        setBusy(null);
        inFlightRef.current = false;
      }
    },
    [current, onDecide, refresh, onToast],
  );

  const onDialogKeyDown = (e: React.KeyboardEvent<HTMLDivElement>) => {
    if (e.key === 'Escape') {
      e.stopPropagation();
      minimize();
      return;
    }
    if (e.key !== 'Tab' || !dialogRef.current) return;
    const nodes = Array.from(
      dialogRef.current.querySelectorAll<HTMLElement>(FOCUSABLE_SELECTOR),
    ).filter((el) => !el.hasAttribute('disabled'));
    if (nodes.length === 0) return;
    const first = nodes[0];
    const last = nodes[nodes.length - 1];
    const active = document.activeElement as HTMLElement | null;
    if (e.shiftKey) {
      if (active === first || !dialogRef.current.contains(active)) {
        e.preventDefault();
        last.focus();
      }
    } else if (active === last || !dialogRef.current.contains(active)) {
      e.preventDefault();
      first.focus();
    }
  };

  if (hidden) return null;

  const risk = current ? approvalRisk(current.tool) : null;
  // The global surface is deliberately conservative: high-risk tools never
  // get the time-limited grant here (the full panel keeps its own behavior).
  const showLongGrant = !!risk && risk.level !== 'high';
  const longGrantRationale = risk?.noLongGrant
    ? 'High-impact tools cannot be pre-approved for 15 minutes; approve each call individually.'
    : risk?.reason;

  return (
    <>
      {open && current && risk && (
        <div
          className="fixed inset-0 z-[70] flex items-end justify-center bg-black/35 backdrop-blur-[2px] sm:items-center sm:p-4"
          onMouseDown={(e) => {
            if (e.target === e.currentTarget) minimize();
          }}
        >
          <div
            ref={dialogRef}
            role="dialog"
            aria-modal="true"
            aria-labelledby="global-approval-title"
            aria-describedby="global-approval-desc"
            onKeyDown={onDialogKeyDown}
            className="flex max-h-[92vh] w-full flex-col overflow-hidden rounded-t-[16px] border border-[#ebebeb] bg-white shadow-[0_8px_28px_rgba(0,0,0,0.18)] sm:max-w-lg sm:rounded-[12px]"
          >
            {/* Header */}
            <div className="flex items-center gap-2.5 border-b border-[#ebebeb] px-4 py-3 sm:px-5">
              <span className="flex h-8 w-8 shrink-0 items-center justify-center rounded-[8px] border border-[#fde68a] bg-[#fffbeb] text-[#b45309]">
                <ShieldAlert className="h-4 w-4" />
              </span>
              <div className="min-w-0 flex-1">
                <h2 id="global-approval-title" className="text-[14.5px] font-semibold leading-tight tracking-[-0.02em] text-[#171717]">
                  Approval required
                </h2>
                <p className="mt-0.5 text-[11.5px] text-[#8f8f8f]">
                  An agent is waiting for a decision. Nothing runs until you respond.
                </p>
              </div>
              <span
                className="shrink-0 rounded-full border border-[#f0d9a8] bg-[#fffbeb] px-2 py-0.5 font-mono text-[10.5px] font-semibold text-[#92400e]"
                aria-label={`Approval 1 of ${queue.length} pending`}
                title="Showing the oldest pending approval first"
              >
                1 of {queue.length}
              </span>
              <button
                type="button"
                onClick={minimize}
                disabled={busy !== null}
                aria-label="Minimize approval dialog without deciding"
                title="Minimize (Esc) — does not approve or deny"
                className="shrink-0 rounded-[6px] p-1.5 text-[#8f8f8f] transition-colors hover:bg-[#f2f2f2] hover:text-[#171717] disabled:opacity-50"
              >
                <X className="h-4 w-4" />
              </button>
            </div>

            {/* Body */}
            <div className="min-h-0 flex-1 overflow-y-auto px-4 py-3.5 sm:px-5 sm:py-4">
              <div className="flex flex-wrap items-center gap-1.5">
                <span className="inline-flex items-center gap-1.5 rounded-full border border-[#fde68a] bg-[#fffbeb] px-2 py-0.5 text-[11px] font-medium text-[#92400e]">
                  pending
                </span>
                <span
                  className={`inline-flex items-center gap-1.5 rounded-full border px-2 py-0.5 text-[11px] font-medium ${
                    risk.level === 'high'
                      ? 'border-[#fbd5d5] bg-[#fff5f5] text-[#c50000]'
                      : risk.level === 'medium'
                        ? 'border-[#fde68a] bg-[#fffbeb] text-[#92400e]'
                        : 'border-[#ebebeb] bg-[#f5f5f5] text-[#4d4d4d]'
                  }`}
                  title={risk.reason}
                >
                  {risk.label}
                </span>
                {risk.noLongGrant && (
                  <span
                    title="High-impact tools cannot use a time-limited grant; each call needs its own approval."
                    className="inline-flex items-center rounded-full border border-[#fbd5d5] bg-[#fff5f5] px-2 py-0.5 text-[10.5px] font-medium text-[#c50000]"
                  >
                    per-call approval
                  </span>
                )}
                <span className="ml-auto font-mono text-[10.5px] text-[#a1a1a1]">
                  {fmtTime(current.created_epoch)}
                </span>
              </div>

              <div className="mt-2.5 flex items-start gap-2">
                <ShieldAlert
                  className={`mt-0.5 h-4 w-4 shrink-0 ${
                    risk.level === 'high'
                      ? 'text-[#c50000]'
                      : risk.level === 'medium'
                        ? 'text-[#b45309]'
                        : 'text-[#8f8f8f]'
                  }`}
                  aria-hidden="true"
                />
                <div className="min-w-0 flex-1">
                  <div className="break-all font-mono text-[15px] font-semibold leading-snug text-[#171717]">
                    {current.tool}
                  </div>
                  <div className="mt-1 flex flex-wrap items-center gap-x-2 gap-y-1 text-[11.5px] text-[#8f8f8f]">
                    <span className="inline-flex min-w-0 items-center gap-1">
                      <span className="font-medium text-[#666]">token</span>
                      <span className="truncate font-mono">{current.token_name || 'unknown token'}</span>
                    </span>
                    <span aria-hidden="true" className="text-[#d4d4d4]">•</span>
                    <span id="global-approval-desc" title={risk.reason} className="min-w-0">
                      {risk.reason}
                    </span>
                  </div>
                </div>
              </div>

              <div className="mt-3 min-w-0">
                <div className="mb-1 font-mono text-[10px] font-semibold uppercase tracking-[0.06em] text-[#a1a1a1]">
                  Request payload
                </div>
                <pre className="max-h-56 overflow-auto whitespace-pre-wrap break-words rounded-[8px] border border-[#ebebeb] bg-[#fafafa] p-2.5 font-mono text-[11.5px] leading-relaxed text-[#333] sm:max-h-72 sm:text-[12px]">
                  {current.detail || '(no payload detail)'}
                </pre>
              </div>

              {!showLongGrant && longGrantRationale && (
                <p
                  className="mt-2.5 flex items-start gap-1.5 rounded-[7px] border border-[#fde68a] bg-[#fffbeb] px-2.5 py-2 text-[11.5px] leading-snug text-[#92400e]"
                  title={longGrantRationale}
                >
                  <Clock className="mt-px h-3.5 w-3.5 shrink-0" aria-hidden="true" />
                  <span>{longGrantRationale}</span>
                </p>
              )}

              {error && (
                <div
                  role="alert"
                  className="mt-3 rounded-[8px] border border-[#fbd5d5] bg-[#fff5f5] px-3 py-2 text-[12.5px] font-medium text-[#c50000]"
                >
                  {error}
                </div>
              )}
            </div>

            {/* Footer actions */}
            <div className="border-t border-[#ebebeb] bg-[#fafafa] px-4 py-3 sm:px-5">
              <div className="grid grid-cols-2 gap-2">
                <button
                  ref={denyButtonRef}
                  type="button"
                  onClick={() => void handleDecide('deny')}
                  disabled={busy !== null}
                  aria-label={`Deny ${current.tool}`}
                  className="inline-flex h-12 items-center justify-center gap-1.5 rounded-[8px] border border-[#fbd5d5] bg-white px-3 text-[15px] font-semibold text-[#c50000] transition-colors hover:bg-[#fff5f5] active:bg-[#ffe8e8] disabled:opacity-50 sm:h-9 sm:text-[13px]"
                >
                  {busy === 'deny' ? <Loader2 className="h-4 w-4 animate-spin" /> : <X className="h-4 w-4" />}
                  {busy === 'deny' ? 'Denying…' : 'Deny'}
                </button>
                <button
                  type="button"
                  onClick={() => void handleDecide('approve')}
                  disabled={busy !== null}
                  aria-label={`Approve ${current.tool}`}
                  className="inline-flex h-12 items-center justify-center gap-1.5 rounded-[8px] border border-[#171717] bg-[#171717] px-3 text-[15px] font-semibold text-white transition-colors hover:bg-[#2b2b2b] active:bg-black disabled:opacity-50 sm:h-9 sm:text-[13px]"
                >
                  {busy === 'approve' ? (
                    <Loader2 className="h-4 w-4 animate-spin" />
                  ) : (
                    <Check className="h-4 w-4" />
                  )}
                  {busy === 'approve' ? 'Approving…' : 'Approve'}
                </button>
                {showLongGrant && (
                  <button
                    type="button"
                    onClick={() => void handleDecide('approve15m')}
                    disabled={busy !== null}
                    title="Approve this tool from this token for 15 minutes"
                    aria-label={`Approve ${current.tool} for 15 minutes`}
                    className="col-span-2 inline-flex h-11 items-center justify-center gap-1.5 rounded-[8px] border border-[#ebebeb] bg-white px-3 text-[13px] font-medium text-[#4d4d4d] transition-colors hover:bg-[#f2f2f2] disabled:opacity-50 sm:col-span-2 sm:h-8 sm:text-[12px]"
                  >
                    {busy === 'approve15m' ? (
                      <Loader2 className="h-3.5 w-3.5 animate-spin" />
                    ) : (
                      <Clock className="h-3.5 w-3.5" />
                    )}
                    {busy === 'approve15m' ? 'Granting…' : 'Approve for 15 min'}
                  </button>
                )}
              </div>
              <div className="mt-2.5 flex items-center justify-between gap-2">
                <button
                  type="button"
                  onClick={onOpenAgents}
                  className="rounded-[5px] px-1 py-0.5 text-[11.5px] font-medium text-[#0070f3] hover:underline"
                >
                  Open full approvals in Agents →
                </button>
                <span aria-live="polite" className="sr-only">
                  {busy
                    ? `Submitting ${busy} decision for ${current.tool}`
                    : `Showing approval 1 of ${queue.length}: ${current.tool}`}
                </span>
              </div>
            </div>
          </div>
        </div>
      )}

      {/* Minimized re-entry pill */}
      {showMinimizedPill && current && (
        <button
          ref={pillRef}
          type="button"
          onClick={() => setMinimized(false)}
          aria-label={`Reopen approval dialog: ${queue.length} pending approval${queue.length === 1 ? '' : 's'}`}
          aria-haspopup="dialog"
          className="fixed right-4 bottom-20 z-[70] inline-flex h-12 items-center gap-2 rounded-full border border-[#f0d9a8] bg-white px-4 text-[13px] font-semibold text-[#92400e] shadow-[0_10px_28px_rgba(0,0,0,0.18)] transition-transform hover:scale-[1.02] md:bottom-6"
        >
          <ShieldAlert className="h-4 w-4 text-[#b45309]" aria-hidden="true" />
          <span>{queue.length} approval{queue.length === 1 ? '' : 's'} waiting</span>
          <span className="rounded-full bg-[#b45309] px-1.5 py-px font-mono text-[10px] font-bold text-white">
            {queue.length}
          </span>
        </button>
      )}
    </>
  );
}
