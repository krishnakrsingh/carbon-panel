import { useEffect, useState } from 'react';
import { RefreshCw, Shield, ShieldCheck } from 'lucide-react';
import { errMsg } from '../lib/api';
import {
  hostApi,
  type FirewallPreset,
  type FirewallRulePayload,
  type FirewallStatus,
  type ListeningPort,
} from '../features/host/api';
import { Badge, Button, ConfirmDialog, PageHeader, Panel } from '../components/UI';

export function FirewallPage({ toast }: { toast?: (m: string, k?: 'ok' | 'err') => void }) {
  const say = toast || (() => {});
  const [ports, setPorts] = useState<ListeningPort[]>([]);
  const [fw, setFw] = useState<FirewallStatus | null>(null);
  const [proto, setProto] = useState('tcp');
  const [port, setPort] = useState('8080');
  const [source, setSource] = useState('');
  const [direction, setDirection] = useState('in');
  const [target, setTarget] = useState<'ACCEPT' | 'DROP' | 'REJECT'>('ACCEPT');
  const [presets, setPresets] = useState<FirewallPreset[]>([]);
  const [preview, setPreview] = useState('');
  const [busy, setBusy] = useState(false);
  const [confirmFw, setConfirmFw] = useState<{ action: string; body: FirewallRulePayload; msg: string } | null>(null);
  const load = () => {
    hostApi.listPorts().then((d) => setPorts(Array.isArray(d) ? d : [])).catch(() => {});
    hostApi.getFirewall().then(setFw).catch(() => {});
    hostApi.getFirewallPresets().then((d) => setPresets(Array.isArray(d?.presets) ? d.presets : [])).catch(() => {});
  };
  useEffect(() => { load(); }, []);

  const submitRule = async (action: string, dryRun: boolean) => {
    const body: FirewallRulePayload = { action, protocol: proto, port: Number(port), source: source.trim() || undefined, direction, target, dry_run: dryRun };
    if (!dryRun) {
      setConfirmFw({
        action,
        body,
        msg: `${action === 'add' ? target : `Remove ${target} for`} ${proto}/${port}${source ? ` from ${source}` : ''} (${direction})?`,
      });
      return;
    }
    setBusy(true);
    try {
      const res = await hostApi.applyFirewallRule(body);
      setPreview((res.command || []).join(' '));
    } catch (e: unknown) {
      say(errMsg(e, 'Firewall rule failed'), 'err');
    } finally {
      setBusy(false);
    }
  };

  return (
    <div>
      <PageHeader
        title="Firewall & Ports"
        subtitle="Inspect listening TCP/UDP sockets and active firewall rules protecting this host."
        actions={
          <div className="flex items-center gap-2">
            <Badge tone={fw?.service_status === 'active' ? 'ok' : 'err'}>
              {fw?.service_status === 'active' ? <ShieldCheck className="h-3 w-3" /> : <Shield className="h-3 w-3" />}
              firewall: {fw?.engine || fw?.service_status || '—'}
            </Badge>
            <Button size="sm" onClick={load}><RefreshCw className="h-3.5 w-3.5" /></Button>
          </div>
        }
      />

      <div className="space-y-4">
        <Panel title={`Listening Ports (${ports.length})`} bodyClass="p-0">
          <div className="overflow-x-auto">
            <table className="w-full text-left text-[12.5px]">
              <thead className="border-b border-[#ebebeb] bg-[#fafafa] font-mono text-[10.5px] uppercase text-[#8f8f8f]">
                <tr><th className="px-4 py-2">Proto</th><th className="px-4 py-2">Port</th><th className="px-4 py-2">Local Address</th><th className="px-4 py-2">State</th><th className="px-4 py-2">Process</th></tr>
              </thead>
              <tbody className="divide-y divide-[#ebebeb]">
                {ports.map((p, i) => (
                  <tr key={i} className="hover:bg-[#fafafa]">
                    <td className="px-4 py-2 font-mono uppercase text-[#666]">{p.proto}</td>
                    <td className="px-4 py-2 font-mono font-semibold text-[#171717]">{p.port}</td>
                    <td className="px-4 py-2 font-mono text-[#4d4d4d]">{p.local}</td>
                    <td className="px-4 py-2"><Badge tone="ok">{p.state}</Badge></td>
                    <td className="px-4 py-2 font-mono text-[11.5px] text-[#666]">{p.process || '—'}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </Panel>

        <Panel title="Firewall Rule Editor" subtitle="Single-rule ACCEPT/DROP/REJECT. Dry-run previews the exact command; unrestricted SSH/panel lockouts are refused server-side.">
          {presets.length > 0 && (
            <div className="mb-3 flex flex-wrap items-center gap-1.5">
              <span className="mr-1 font-mono text-[10.5px] uppercase text-[#8f8f8f]">Presets:</span>
              {presets.map((pr) => (
                <button
                  key={pr.id}
                  type="button"
                  onClick={() => {
                    setDirection(pr.direction || 'in');
                    setProto(pr.protocol || 'tcp');
                    setPort(String(pr.port));
                    setTarget(pr.target || 'ACCEPT');
                    setSource('');
                  }}
                  className="rounded-full border border-[#ebebeb] bg-[#fafafa] px-2.5 py-0.5 text-[11.5px] font-medium text-[#4d4d4d] hover:border-[#171717] hover:text-[#171717]"
                >
                  {pr.label} ({pr.port}/{pr.protocol})
                </button>
              ))}
            </div>
          )}
          <div className="flex flex-wrap items-end gap-2">
            <label className="text-[11px] font-medium text-[#555]">Action
              <select value={target} onChange={(e) => setTarget(e.target.value as 'ACCEPT' | 'DROP' | 'REJECT')} className="mt-1 block rounded-[6px] border border-[#ebebeb] px-2 py-1.5 text-[13px]">
                <option value="ACCEPT">ACCEPT</option>
                <option value="DROP">DROP</option>
                <option value="REJECT">REJECT</option>
              </select>
            </label>
            <label className="text-[11px] font-medium text-[#555]">Direction
              <select value={direction} onChange={(e) => setDirection(e.target.value)} className="mt-1 block rounded-[6px] border border-[#ebebeb] px-2 py-1.5 text-[13px]">
                <option value="in">Inbound</option>
                <option value="out">Outbound</option>
              </select>
            </label>
            <label className="text-[11px] font-medium text-[#555]">Protocol
              <select value={proto} onChange={(e) => setProto(e.target.value)} className="mt-1 block rounded-[6px] border border-[#ebebeb] px-2 py-1.5 text-[13px]">
                <option value="tcp">TCP</option>
                <option value="udp">UDP</option>
              </select>
            </label>
            <label className="text-[11px] font-medium text-[#555]">Port
              <input type="number" min={1} max={65535} value={port} onChange={(e) => setPort(e.target.value)} className="mt-1 block w-24 rounded-[6px] border border-[#ebebeb] px-2 py-1.5 text-[13px]" />
            </label>
            <label className="flex-1 text-[11px] font-medium text-[#555]">Source (optional IP/CIDR)
              <input value={source} onChange={(e) => setSource(e.target.value)} placeholder="203.0.113.0/24" className="mt-1 block w-full rounded-[6px] border border-[#ebebeb] px-2 py-1.5 font-mono text-[13px]" />
            </label>
            <Button size="sm" disabled={busy} onClick={() => submitRule('add', true)}>Dry run</Button>
            <Button size="sm" variant="primary" disabled={busy} onClick={() => submitRule('add', false)}>Allow</Button>
            <Button size="sm" disabled={busy} onClick={() => submitRule('delete', false)}>Remove allow</Button>
          </div>
          {preview && (
            <pre className="mt-3 overflow-auto rounded-[8px] bg-[#171717] p-3 font-mono text-[11.5px] text-[#ededed]">{preview}</pre>
          )}
        </Panel>

        <Panel title="Active Rules">
          {fw?.rules ? (
            <pre className="max-h-96 overflow-auto rounded-[8px] bg-[#171717] p-3.5 font-mono text-[11.5px] leading-relaxed text-[#ededed]">
              {fw.rules}
            </pre>
          ) : (
            <p className="text-[13px] text-[#8f8f8f]">{fw?.note || 'No firewall rules returned.'}</p>
          )}
        </Panel>
      </div>
      <ConfirmDialog
        open={!!confirmFw}
        title="Apply firewall rule"
        message={confirmFw?.msg || ''}
        confirmLabel="Apply"
        onConfirm={async () => {
          if (!confirmFw) return;
          setBusy(true);
          try {
            await hostApi.applyFirewallRule(confirmFw.body);
            say(`Firewall rule ${confirmFw.action} applied`);
            setPreview('');
            load();
          } catch (e: unknown) { say(errMsg(e, 'Firewall rule failed'), 'err'); }
          finally { setBusy(false); }
        }}
        onClose={() => setConfirmFw(null)}
      />
    </div>
  );
}
