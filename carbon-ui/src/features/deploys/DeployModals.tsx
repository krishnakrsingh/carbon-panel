import React from 'react';
import { Square } from 'lucide-react';
import { errMsg, fmtTime } from '../../lib/api';
import { Badge, Button, Modal } from '../../components/UI';
import { deploysApi, type DeployHistoryRun, type DeployPipeline } from './api';

export function DeployHistoryModal({
  histItem,
  onClose,
}: {
  histItem: DeployPipeline | null;
  onClose: () => void;
}) {
  return (
    <Modal open={!!histItem} title={histItem ? `${histItem.name} · History & Logs` : 'History'} onClose={onClose}>
      {histItem && (
        <div className="space-y-3">
          {(histItem.history || []).length === 0 ? (
            <p className="text-[12.5px] text-[#8f8f8f]">No deploy runs recorded yet.</p>
          ) : (
            <div className="space-y-1.5">
              {(histItem.history || []).map((r: DeployHistoryRun, i: number) => (
                <div key={i} className="flex items-center justify-between rounded-[6px] border border-[#ebebeb] px-3 py-1.5 text-[12px]">
                  <div className="flex min-w-0 items-center gap-2">
                    <Badge tone={r.status === 'success' ? 'ok' : r.status === 'rolled_back' ? 'warn' : 'err'}>{r.status}</Badge>
                    <div className="min-w-0">
                      <div className="truncate">{r.commit_message || r.note}</div>
                      {r.commit && <div className="font-mono text-[10.5px] text-[#8f8f8f]">{r.commit}</div>}
                    </div>
                  </div>
                  <span className="text-[#8f8f8f]">{r.duration_secs}s · {fmtTime(r.started_epoch)}</span>
                </div>
              ))}
            </div>
          )}
          {histItem.last_log && (
            <pre className="max-h-64 overflow-auto rounded-[8px] border border-[#ebebeb] bg-[#fafafa] p-3 font-mono text-[11px] leading-relaxed">
              {histItem.last_log}
            </pre>
          )}
        </div>
      )}
    </Modal>
  );
}

export function LiveBuildLogModal({
  liveLog,
  onCancel,
  onClose,
  toast,
}: {
  liveLog: { id: string; name: string; lines: string[]; status: 'running' | 'done' } | null;
  onCancel: (id: string) => void;
  onClose: () => void;
  toast: (m: string, k?: 'ok' | 'err') => void;
}) {
  return (
    <Modal
      open={!!liveLog}
      title={liveLog ? `${liveLog.name} · Live Build Logs` : 'Live Build Logs'}
      wide
      onClose={onClose}
      footer={
        <>
          {liveLog && (
            <Button onClick={() => { navigator.clipboard.writeText(liveLog.lines.join('\n')); toast('Logs copied'); }}>
              Copy Logs
            </Button>
          )}
          <Button variant="primary" onClick={onClose}>Close</Button>
        </>
      }
    >
      {liveLog && (
        <div className="space-y-2">
          <div className="flex items-center justify-between text-[12px]">
            <div className="flex items-center gap-2">
              <Badge tone={liveLog.status === 'running' ? 'warn' : 'ok'}>
                {liveLog.status === 'running' ? 'Streaming live…' : 'Stream finished'}
              </Badge>
              {liveLog.status === 'running' && (
                <Button size="sm" variant="danger" onClick={() => onCancel(liveLog.id)}>
                  <Square className="h-3 w-3" /> Cancel Build
                </Button>
              )}
            </div>
            <span className="font-mono text-[11px] text-[#8f8f8f]">{liveLog.lines.length} lines</span>
          </div>
          <pre className="max-h-[420px] overflow-auto rounded-[8px] border border-[#ebebeb] bg-[#111] p-3 font-mono text-[11.5px] leading-relaxed text-[#eaeaea]">
            {liveLog.lines.join('\n') || 'Waiting for build output…'}
          </pre>
        </div>
      )}
    </Modal>
  );
}

export function PreviewModal({
  previewModal,
  setPreviewModal,
  onReload,
  toast,
}: {
  previewModal: { id: string; name: string; pr: string } | null;
  setPreviewModal: React.Dispatch<React.SetStateAction<{ id: string; name: string; pr: string } | null>>;
  onReload: () => void;
  toast: (m: string, k?: 'ok' | 'err') => void;
}) {
  return (
    <Modal
      open={!!previewModal}
      title={previewModal ? `PR Preview - ${previewModal.name}` : 'PR Preview'}
      onClose={() => setPreviewModal(null)}
      footer={
        <>
          <Button onClick={() => setPreviewModal(null)}>Close</Button>
          <Button
            variant="danger"
            disabled={!previewModal?.pr}
            onClick={async () => {
              if (!previewModal) return;
              try {
                await deploysApi.preview(previewModal.id, Number(previewModal.pr), 'down');
                toast(`Preview for PR #${previewModal.pr} torn down`);
                setPreviewModal(null);
                onReload();
              } catch (e: unknown) {
                toast(errMsg(e), 'err');
              }
            }}
          >
            Tear Down
          </Button>
          <Button
            variant="primary"
            disabled={!previewModal?.pr}
            onClick={async () => {
              if (!previewModal) return;
              try {
                const r = await deploysApi.preview(previewModal.id, Number(previewModal.pr));
                toast(`Preview live at https://${r.domain}`);
                setPreviewModal(null);
                onReload();
              } catch (e: unknown) {
                toast(errMsg(e), 'err');
              }
            }}
          >
            Deploy Preview
          </Button>
        </>
      }
    >
      {previewModal && (
        <label className="block">
          <span className="mb-1.5 block text-[12px] font-medium text-[#4d4d4d]">Pull request number</span>
          <input
            autoFocus
            type="number"
            min={1}
            value={previewModal.pr}
            onChange={(e) => setPreviewModal({ ...previewModal, pr: e.target.value })}
            placeholder="7"
            className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[13px] outline-none focus:border-[#171717]"
          />
          <span className="mt-1.5 block text-[11.5px] text-[#8f8f8f]">
            Builds the PR branch into an ephemeral container at pr-&lt;n&gt;.&lt;base-domain&gt;. Webhook events drive the same lifecycle automatically when previews are enabled.
          </span>
        </label>
      )}
    </Modal>
  );
}

export function DeployKeyModal({
  keyModal,
  setKeyModal,
  toast,
}: {
  keyModal: { id: string; name: string; has_key: boolean; public_key: string } | null;
  setKeyModal: React.Dispatch<React.SetStateAction<{ id: string; name: string; has_key: boolean; public_key: string } | null>>;
  toast: (m: string, k?: 'ok' | 'err') => void;
}) {
  return (
    <Modal
      open={!!keyModal}
      title={keyModal ? `SSH Deploy Key · ${keyModal.name}` : 'SSH Deploy Key'}
      onClose={() => setKeyModal(null)}
      footer={
        <>
          {keyModal?.has_key && (
            <Button
              variant="danger"
              onClick={async () => {
                try {
                  await deploysApi.deleteDeployKey(keyModal.id);
                  setKeyModal({ ...keyModal, has_key: false, public_key: '' });
                  toast('Deploy key deleted');
                } catch (e: unknown) {
                  toast(errMsg(e), 'err');
                }
              }}
            >
              Revoke Key
            </Button>
          )}
          <Button onClick={() => setKeyModal(null)}>Close</Button>
          <Button
            variant="primary"
            onClick={async () => {
              if (!keyModal) return;
              try {
                const r = await deploysApi.generateDeployKey(keyModal.id);
                setKeyModal({ ...keyModal, has_key: true, public_key: r.public_key || '' });
                toast('Generated ed25519 deploy key');
              } catch (e: unknown) {
                toast(errMsg(e), 'err');
              }
            }}
          >
            {keyModal?.has_key ? 'Regenerate Key' : 'Generate Key'}
          </Button>
        </>
      }
    >
      {keyModal && (
        <div className="space-y-3 text-[12.5px]">
          <p className="text-[#666]">
            Paste this public key into <strong>GitHub → Repo Settings → Deploy keys</strong> to pull private repositories over SSH. The private key is stored with <span className="font-mono">0600</span> permissions on the server.
          </p>
          {keyModal.has_key ? (
            <div className="space-y-2">
              <pre className="overflow-x-auto whitespace-pre-wrap break-all rounded-[8px] border border-[#ebebeb] bg-[#fafafa] p-3 font-mono text-[11.5px] text-[#171717]">
                {keyModal.public_key}
              </pre>
              <Button
                size="sm"
                onClick={() => { navigator.clipboard.writeText(keyModal.public_key).catch(() => {}); toast('Public key copied'); }}
              >
                Copy Public Key
              </Button>
            </div>
          ) : (
            <div className="rounded-[8px] border border-dashed border-[#d4d4d4] p-4 text-center text-[#8f8f8f]">
              No deploy key generated for this project yet.
            </div>
          )}
        </div>
      )}
    </Modal>
  );
}
