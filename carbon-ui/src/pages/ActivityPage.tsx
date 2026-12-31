import { useEffect, useMemo, useState } from 'react';
import { CheckCircle2, Download, RefreshCw, Search, ShieldAlert, ShieldCheck } from 'lucide-react';
import { errMsg, fmtTime } from '../lib/api';
import { observabilityApi, type ActivityEvent, type ActivityVerifyResult } from '../features/observability/api';
import { Badge, Button, Callout, EmptyState, FilterBar, PageHeader, Panel } from '../components/UI';

function actionTone(event: ActivityEvent): 'ok' | 'err' | 'warn' | 'blue' {
  const action = (event.action || '').toLowerCase();
  if (action.includes('denied') || event.status !== 'ok') return 'err';
  if (action.includes('approval.approved')) return 'blue';
  if (action.includes('approval') || action.includes('pause')) return 'warn';
  return 'ok';
}

export function ActivityPage() {
  const [list, setList] = useState<ActivityEvent[]>([]);
  const [q, setQ] = useState('');
  const [statusFilter, setStatusFilter] = useState<'all' | 'ok' | 'err'>('all');
  const [verifying, setVerifying] = useState(false);
  const [verifyResult, setVerifyResult] = useState<ActivityVerifyResult | null>(null);
  const [verifyError, setVerifyError] = useState<string | null>(null);

  const load = () =>
    observabilityApi
      .listActivity()
      .then((d) => setList(Array.isArray(d) ? d : []))
      .catch(() => {});

  useEffect(() => {
    load();
  }, []);

  const verifyChain = async () => {
    setVerifying(true);
    setVerifyError(null);
    try {
      const res = await observabilityApi.verifyActivity();
      setVerifyResult(res);
    } catch (e: unknown) {
      setVerifyResult(null);
      setVerifyError(errMsg(e, 'Could not verify audit chain'));
    } finally {
      setVerifying(false);
    }
  };

  const filtered = useMemo(() => {
    const query = q.trim().toLowerCase();
    return list.filter((a) => {
      if (statusFilter === 'ok' && a.status !== 'ok') return false;
      if (statusFilter === 'err' && a.status === 'ok') return false;
      if (!query) return true;
      return `${a.action || ''} ${a.detail || ''} ${a.actor || ''}`.toLowerCase().includes(query);
    });
  }, [list, q, statusFilter]);

  const downloadFile = (name: string, content: string, type: string) => {
    const blob = new Blob([content], { type });
    const a = document.createElement('a');
    a.href = URL.createObjectURL(blob);
    a.download = name;
    a.click();
    URL.revokeObjectURL(a.href);
  };

  const exportJson = () => {
    downloadFile('carbon-activity.json', JSON.stringify(filtered, null, 2), 'application/json');
  };

  const exportCsv = () => {
    const esc = (v: unknown) => `"${String(v ?? '').replace(/"/g, '""')}"`;
    const rows = [
      ['timestamp', 'seq', 'action', 'status', 'actor', 'detail'].join(','),
      ...filtered.map((a) =>
        [esc(fmtTime(a.ts)), esc(a.seq ?? ''), esc(a.action), esc(a.status), esc(a.actor ?? ''), esc(a.detail)].join(','),
      ),
    ];
    downloadFile('carbon-activity.csv', rows.join('\n'), 'text/csv');
  };

  const chainOk = verifyResult ? verifyResult.valid ?? verifyResult.ok ?? !verifyResult.error : null;
  const checkedCount = verifyResult?.checked ?? verifyResult?.total;

  return (
    <div className="space-y-4">
      <PageHeader
        title="Activity & Audit"
        subtitle="Tamper-evident SHA-256 hash-chained trail of every operator and AI agent action."
        actions={
          <>
            <FilterBar query={q} onQueryChange={setQ} placeholder="Filter actions or details…">
              <div className="inline-flex rounded-[6px] border border-line bg-surface-muted p-0.5">
                {(['all', 'ok', 'err'] as const).map((s) => (
                  <button
                    key={s}
                    type="button"
                    onClick={() => setStatusFilter(s)}
                    className={`h-6 rounded-[4px] px-2.5 text-[11px] font-medium uppercase transition-colors ${
                      statusFilter === s
                        ? 'border border-line bg-surface text-fg'
                        : 'border border-transparent text-fg-muted hover:text-fg'
                    }`}
                  >
                    {s}
                  </button>
                ))}
              </div>
            </FilterBar>
            <Button size="sm" onClick={verifyChain} disabled={verifying}>
              <ShieldCheck className="h-3.5 w-3.5" /> {verifying ? 'Verifying…' : 'Verify Chain'}
            </Button>
            <Button size="sm" onClick={exportCsv} disabled={filtered.length === 0}>
              <Download className="h-3.5 w-3.5" /> CSV
            </Button>
            <Button size="sm" onClick={exportJson} disabled={filtered.length === 0}>
              <Download className="h-3.5 w-3.5" /> JSON
            </Button>
            <Button size="sm" onClick={load} aria-label="Refresh activity">
              <RefreshCw className="h-3.5 w-3.5" />
            </Button>
          </>
        }
      />

      {verifyError && (
        <Callout tone="danger" title="Chain verification failed">
          {verifyError}
        </Callout>
      )}

      {verifyResult && (
        <Callout
          tone={chainOk ? 'ok' : 'danger'}
          title={
            <span className="inline-flex items-center gap-1.5">
              {chainOk ? <CheckCircle2 className="h-4 w-4" /> : <ShieldAlert className="h-4 w-4" />}
              {chainOk
                ? `Audit chain verified intact${typeof checkedCount === 'number' ? ` (${checkedCount} entries)` : ''}`
                : 'Audit chain integrity break detected'}
            </span>
          }
          action={
            <button
              type="button"
              onClick={() => setVerifyResult(null)}
              className="text-[11.5px] font-medium underline hover:no-underline"
            >
              Dismiss
            </button>
          }
        >
          {verifyResult.message ||
            verifyResult.error ||
            (verifyResult.broken_seq != null || verifyResult.first_break != null
              ? `First broken entry at seq ${verifyResult.broken_seq ?? verifyResult.first_break}.`
              : 'Every chained SHA-256 link matches its predecessor.')}
        </Callout>
      )}

      <Panel bodyClass="p-0">
        {filtered.length === 0 ? (
          <EmptyState
            icon={<Search className="h-5 w-5" />}
            title={list.length === 0 ? 'No activity recorded yet' : 'No matching events'}
            desc={
              list.length === 0
                ? 'Actions across Carbon and paired MCP agents will appear here.'
                : 'Try clearing your search or status filter.'
            }
          />
        ) : (
          <div className="overflow-x-auto">
            <table className="w-full text-left text-[12.5px]">
              <thead className="border-b border-line bg-surface-muted font-mono text-[10px] uppercase tracking-[0.06em] text-fg-muted">
                <tr>
                  <th className="px-4 py-2">Time</th>
                  <th className="px-4 py-2">Action</th>
                  <th className="px-4 py-2">Detail</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-line">
                {filtered.map((a, i) => (
                  <tr key={`${a.seq ?? a.ts}-${i}`} className="hover:bg-surface-hover">
                    <td className="whitespace-nowrap px-4 py-2.5 font-mono text-[11.5px] text-fg-muted tabular-nums">
                      {fmtTime(a.ts)}
                    </td>
                    <td className="whitespace-nowrap px-4 py-2.5">
                      <Badge tone={actionTone(a)}>{a.action}</Badge>
                    </td>
                    <td className="px-4 py-2.5 font-mono text-[12px] text-fg-secondary break-words">
                      {a.actor ? <span className="mr-2 text-fg-muted">[{a.actor}]</span> : null}
                      {a.detail}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </Panel>
    </div>
  );
}
