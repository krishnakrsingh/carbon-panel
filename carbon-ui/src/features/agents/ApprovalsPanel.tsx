import { useState } from 'react';
import {
  Bell,
  BellOff,
  Check,
  ChevronDown,
  Clock,
  KeyRound,
  RefreshCw,
  ShieldAlert,
  X,
} from 'lucide-react';
import { fmtTime } from '../../lib/api';
import { Badge, Button, Panel } from '../../components/UI';
import type { McpApprovalRecord } from './api';
import { approvalRisk } from './approvalRisk';
import type { ApprovalNotificationControls } from './useApprovalNotifications';

export type ApprovalDecision = 'approve' | 'approve15m' | 'deny';

export interface ApprovalsPanelProps {
  approvals: McpApprovalRecord[];
  onDecide: (approval: McpApprovalRecord, decision: ApprovalDecision) => Promise<void> | void;
  onRefresh?: () => void;
  notifications?: ApprovalNotificationControls;
}

type BadgeTone = 'neutral' | 'ok' | 'blue' | 'warn' | 'err';

function statusTone(status: string): BadgeTone {
  if (status === 'approved' || status === 'consumed') return 'ok';
  if (status === 'denied') return 'err';
  if (status === 'expired') return 'neutral';
  return 'warn';
}

function riskTone(level: 'high' | 'medium' | 'low'): BadgeTone {
  if (level === 'high') return 'err';
  if (level === 'medium') return 'warn';
  return 'neutral';
}

/** Scrollable, expandable payload. The server already caps detail at 2000 chars. */
function ApprovalDetail({
  detail,
  truncated,
  detailLen,
}: {
  detail: string;
  truncated?: boolean;
  detailLen?: number;
}) {
  const [expanded, setExpanded] = useState(false);
  const text = detail || '';
  const expandable = text.length > 220 || text.includes('\n');

  return (
    <div className="mt-2.5 min-w-0">
      <div className="mb-1 flex items-center justify-between gap-2">
        <span className="font-mono text-[10px] font-semibold uppercase tracking-[0.06em] text-[#a1a1a1]">
          Payload detail
        </span>
        {expandable && (
          <button
            type="button"
            onClick={() => setExpanded((v) => !v)}
            aria-expanded={expanded}
            className="inline-flex shrink-0 items-center gap-1 rounded-[5px] px-1.5 py-0.5 text-[11px] font-medium text-[#0070f3] hover:bg-[#f0f7ff]"
          >
            {expanded ? 'Collapse' : 'Expand'}
            <ChevronDown className={`h-3 w-3 transition-transform ${expanded ? 'rotate-180' : ''}`} />
          </button>
        )}
      </div>
      <pre
        className={`overflow-auto whitespace-pre-wrap break-words rounded-[8px] border border-[#ebebeb] bg-[#fafafa] p-2.5 font-mono text-[11.5px] leading-relaxed text-[#333] sm:text-[12px] ${
          expanded ? 'max-h-[30rem]' : 'max-h-28'
        }`}
      >
        {text || '(no payload detail)'}
      </pre>
      {truncated && (
        <p className="mt-1 text-[10.5px] leading-snug text-[#b45309]">
          Display capped at 2000 characters
          {typeof detailLen === 'number' && detailLen > 0 ? ` (full payload ${detailLen} chars)` : ''}
          ; the approval digest still binds the complete payload.
        </p>
      )}
    </div>
  );
}

function ApprovalCard({
  approval,
  busyDecision,
  onAct,
}: {
  approval: McpApprovalRecord;
  busyDecision: ApprovalDecision | null;
  onAct: (decision: ApprovalDecision) => void;
}) {
  const risk = approvalRisk(approval.tool);
  const highImpact = risk.noLongGrant;
  const anyBusy = busyDecision !== null;

  return (
    <div
      data-testid="approval-card"
      data-approval-id={approval.id}
      className="rounded-[10px] border border-[#f0d9a8] bg-white p-3 shadow-[0_1px_2px_rgba(0,0,0,0.04)] sm:p-4"
    >
      <div className="flex flex-wrap items-center gap-1.5">
        <Badge tone="warn">pending</Badge>
        <Badge tone={riskTone(risk.level)}>{risk.label}</Badge>
        {highImpact && (
          <span
            title="High-impact tools cannot use a time-limited grant; each call needs its own approval."
            className="inline-flex items-center rounded-full border border-[#fbd5d5] bg-[#fff5f5] px-2 py-0.5 text-[10.5px] font-medium text-[#c50000]"
          >
            per-call approval
          </span>
        )}
        <span className="ml-auto font-mono text-[10.5px] text-[#a1a1a1]">
          {fmtTime(approval.created_epoch)}
        </span>
      </div>

      <div className="mt-2 flex items-start gap-2">
        <ShieldAlert
          className={`mt-0.5 h-4 w-4 shrink-0 ${
            risk.level === 'high' ? 'text-[#c50000]' : risk.level === 'medium' ? 'text-[#b45309]' : 'text-[#8f8f8f]'
          }`}
        />
        <div className="min-w-0 flex-1">
          <div className="break-all font-mono text-[14px] font-semibold leading-snug text-[#171717] sm:text-[13.5px]">
            {approval.tool}
          </div>
          <div className="mt-1 flex flex-wrap items-center gap-x-2 gap-y-1 text-[11.5px] text-[#8f8f8f]">
            <span className="inline-flex min-w-0 items-center gap-1">
              <KeyRound className="h-3 w-3 shrink-0" />
              <span className="truncate font-mono">{approval.token_name || 'unknown token'}</span>
            </span>
            <span aria-hidden="true" className="text-[#d4d4d4]">•</span>
            <span title={risk.reason} className="min-w-0">
              {risk.reason}
            </span>
          </div>
        </div>
      </div>

      <ApprovalDetail
        detail={approval.detail}
        truncated={approval.detail_truncated}
        detailLen={approval.detail_len}
      />

      {/* Touch-first actions: large targets on phones, compact row on sm+ */}
      <div className="mt-3 grid grid-cols-2 gap-2 sm:flex sm:flex-wrap sm:items-center sm:justify-end">
        <button
          type="button"
          onClick={() => onAct('approve')}
          disabled={anyBusy}
          aria-label={`Approve ${approval.tool}`}
          className="inline-flex h-12 items-center justify-center gap-1.5 rounded-[8px] border border-[#171717] bg-[#171717] px-3 text-[15px] font-semibold text-white transition-colors hover:bg-[#2b2b2b] active:bg-black disabled:opacity-50 sm:h-9 sm:px-4 sm:text-[13px]"
        >
          <Check className="h-4 w-4 sm:h-3.5 sm:w-3.5" />
          {busyDecision === 'approve' ? 'Approving…' : 'Approve'}
        </button>
        <button
          type="button"
          onClick={() => onAct('deny')}
          disabled={anyBusy}
          aria-label={`Deny ${approval.tool}`}
          className="inline-flex h-12 items-center justify-center gap-1.5 rounded-[8px] border border-[#fbd5d5] bg-white px-3 text-[15px] font-semibold text-[#c50000] transition-colors hover:bg-[#fff5f5] active:bg-[#ffe8e8] disabled:opacity-50 sm:h-9 sm:px-4 sm:text-[13px]"
        >
          <X className="h-4 w-4 sm:h-3.5 sm:w-3.5" />
          {busyDecision === 'deny' ? 'Denying…' : 'Deny'}
        </button>
        <button
          type="button"
          onClick={() => onAct('approve15m')}
          disabled={anyBusy || highImpact}
          title={
            highImpact
              ? 'High-impact tools cannot be pre-approved for 15 minutes; approve each call individually.'
              : 'Approve this tool from this token for 15 minutes'
          }
          aria-label={`Allow ${approval.tool} for 15 minutes`}
          className="col-span-2 inline-flex h-10 items-center justify-center gap-1.5 rounded-[8px] border border-[#ebebeb] bg-white px-3 text-[13px] font-medium text-[#4d4d4d] transition-colors hover:bg-[#f2f2f2] disabled:cursor-not-allowed disabled:opacity-50 sm:col-auto sm:h-8 sm:px-3 sm:text-[12px]"
        >
          <Clock className="h-3.5 w-3.5" />
          {highImpact ? '15-min grant unavailable for this tool' : busyDecision === 'approve15m' ? 'Granting…' : 'Allow this tool for 15 min'}
        </button>
      </div>
    </div>
  );
}

export function ApprovalsPanel({ approvals, onDecide, onRefresh, notifications }: ApprovalsPanelProps) {
  const [busy, setBusy] = useState<{ id: string; decision: ApprovalDecision } | null>(null);
  const [showRecent, setShowRecent] = useState(false);

  const pending = approvals.filter((a) => a.status === 'pending');
  const recent = approvals.filter((a) => a.status !== 'pending').slice(0, 10);

  const browserSupported = notifications?.browserSupported ?? false;
  const permission = notifications?.permission ?? 'unsupported';

  const act = async (approval: McpApprovalRecord, decision: ApprovalDecision) => {
    setBusy({ id: approval.id, decision });
    try {
      await onDecide(approval, decision);
    } catch {
      // The parent owns error reporting (toast); this only prevents an
      // unhandled rejection and ensures the busy state is cleared below.
    } finally {
      setBusy((current) => (current?.id === approval.id && current.decision === decision ? null : current));
    }
  };

  return (
    <Panel
      title="Approval Requests"
      subtitle="Risky calls (launch_app, exec, deploys, power, firewall) pause here in-turn — approve from your phone and the agent continues immediately."
      className="mt-4"
      actions={
        <div className="flex items-center gap-2">
          {browserSupported && permission === 'granted' && (
            <span className="inline-flex items-center gap-1 rounded-full border border-[#a7f3d0] bg-[#ecfdf5] px-2 py-0.5 text-[11px] font-medium text-[#065f46]">
              <Bell className="h-3 w-3" />
              Alerts on
            </span>
          )}
          {browserSupported && permission === 'denied' && (
            <span
              title="Browser notifications are blocked for this site. Allow them in the browser's site settings to receive alerts outside this tab."
              className="inline-flex items-center gap-1 text-[11px] font-medium text-[#8f8f8f]"
            >
              <BellOff className="h-3.5 w-3.5" />
              Browser alerts blocked
            </span>
          )}
          <Button size="sm" onClick={onRefresh} aria-label="Refresh approvals">
            <RefreshCw className="h-3.5 w-3.5" />
            <span className="hidden sm:inline">Refresh</span>
          </Button>
        </div>
      }
    >
      {browserSupported && permission === 'default' && (
        <div className="mb-3 flex flex-col gap-2.5 rounded-[8px] border border-[#d3e5ff] bg-[#f0f7ff] px-3 py-2.5 sm:flex-row sm:items-center sm:justify-between">
          <div className="flex items-start gap-2 text-[12px] leading-snug text-[#0761d1]">
            <Bell className="mt-0.5 h-4 w-4 shrink-0" />
            <span>
              Enable browser notifications to get alerted the moment an agent requests approval. In-app
              alerts and the nav badge work even without this.
            </span>
          </div>
          <button
            type="button"
            onClick={() => void notifications?.enableBrowserNotifications()}
            className="inline-flex h-11 shrink-0 items-center justify-center gap-1.5 rounded-[7px] bg-[#0070f3] px-4 text-[13.5px] font-semibold text-white transition-colors hover:bg-[#0060df] active:bg-[#0051c2] sm:h-8 sm:text-[12.5px]"
          >
            <Bell className="h-4 w-4 sm:h-3.5 sm:w-3.5" />
            Enable notifications
          </button>
        </div>
      )}

      {pending.length === 0 ? (
        <div className="rounded-[8px] border border-dashed border-[#e0e0e0] bg-[#fafafa] px-4 py-8 text-center">
          <ShieldAlert className="mx-auto mb-2 h-5 w-5 text-[#a1a1a1]" />
          <p className="text-[13px] font-semibold text-[#4d4d4d]">No pending approvals</p>
          <p className="mx-auto mt-1 max-w-md text-[12px] text-[#8f8f8f]">
            Risky agent calls will appear here as cards and pause until you approve or deny them.
          </p>
        </div>
      ) : (
        <div className="space-y-3">
          {pending.map((a) => (
            <ApprovalCard
              key={a.id}
              approval={a}
              busyDecision={busy?.id === a.id ? busy.decision : null}
              onAct={(decision) => void act(a, decision)}
            />
          ))}
        </div>
      )}

      {recent.length > 0 && (
        <div className="mt-4 border-t border-[#f0f0f0] pt-3">
          <button
            type="button"
            onClick={() => setShowRecent((v) => !v)}
            aria-expanded={showRecent}
            className="flex w-full items-center gap-2 rounded-[5px] px-1 py-1 text-left hover:bg-[#fafafa]"
          >
            <span className="font-mono text-[10px] font-semibold uppercase tracking-[0.06em] text-[#a1a1a1]">
              Recent decisions ({recent.length})
            </span>
            <ChevronDown
              className={`h-3.5 w-3.5 text-[#a1a1a1] transition-transform ${showRecent ? '' : '-rotate-90'}`}
            />
          </button>
          {showRecent && (
            <ul className="mt-2 space-y-1.5">
              {recent.map((a) => (
                <li key={a.id} className="rounded-[8px] border border-[#f0f0f0] bg-[#fcfcfc] px-3 py-2">
                  <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
                    <Badge tone={statusTone(a.status)}>{a.status}</Badge>
                    <span className="font-mono text-[12px] font-medium text-[#171717]">{a.tool}</span>
                    <span className="ml-auto text-[11px] text-[#a1a1a1]">
                      {a.token_name} · {fmtTime(a.created_epoch)}
                    </span>
                  </div>
                  {a.detail && (
                    <p className="mt-1 line-clamp-2 break-all font-mono text-[11px] leading-snug text-[#777]">
                      {a.detail}
                    </p>
                  )}
                </li>
              ))}
            </ul>
          )}
        </div>
      )}
    </Panel>
  );
}
