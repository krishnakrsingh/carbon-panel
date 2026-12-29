import React, { useState } from 'react';
import { FileCode, Plus, Trash2 } from 'lucide-react';
import { errMsg, fmtTime } from '../../lib/api';
import { Badge, Button, EmptyState, Modal, Panel } from '../../components/UI';
import { sitesApi, type AcmeAccount, type CertRecord, type SiteRecord } from './api';

const EMPTY_CERT = { name: '', cert_pem: '', key_pem: '' };
const EMPTY_ACME = { domains: '', challenge: 'http-01', site_id: '', staging: false, email: '' };

export function CertsPanel({
  certs,
  sites,
  acmeAccount,
  onReloadCerts,
  onReloadAll,
  onReloadAcme,
  onConfirm,
  toast,
}: {
  certs: CertRecord[];
  sites: SiteRecord[];
  acmeAccount: AcmeAccount | null;
  onReloadCerts: () => void;
  onReloadAll: () => void;
  onReloadAcme: () => void;
  onConfirm: (state: { title: string; message: string; onConfirm: () => Promise<void> }) => void;
  toast: (m: string, k?: 'ok' | 'err') => void;
}) {
  const [certOpen, setCertOpen] = useState(false);
  const [certForm, setCertForm] = useState(EMPTY_CERT);
  const [acmeOpen, setAcmeOpen] = useState(false);
  const [acmeForm, setAcmeForm] = useState(EMPTY_ACME);
  const [acmeBusy, setAcmeBusy] = useState(false);
  const [renewing, setRenewing] = useState('');

  const renew = async (id?: string) => {
    setRenewing(id || 'due');
    try {
      const r = await sitesApi.renewAcme(id);
      if (id) {
        const row = (r.results || [])[0];
        toast(row?.ok ? 'Certificate renewed' : row?.error || 'Renewal failed', row?.ok ? 'ok' : 'err');
      } else {
        toast(r.renewed ? `Renewed ${r.renewed} certificate(s)` : 'No certificates due for renewal');
      }
      onReloadAll();
    } catch (e: unknown) {
      toast(errMsg(e), 'err');
    } finally {
      setRenewing('');
    }
  };

  return (
    <div className="mt-4">
      <Panel
        title={`TLS Certificates (${certs.length})`}
        bodyClass="p-0"
        actions={
          <div className="flex gap-2">
            {certs.some((c) => c.acme) && (
              <Button size="sm" disabled={!!renewing} onClick={() => renew()}>
                {renewing === 'due' ? 'Renewing...' : 'Renew due'}
              </Button>
            )}
            <Button size="sm" onClick={() => { onReloadAcme(); setAcmeOpen(true); }}>
              {"Let's Encrypt"}
            </Button>
            <Button size="sm" variant="primary" onClick={() => setCertOpen(true)}>
              <Plus className="h-3.5 w-3.5" /> Upload
            </Button>
          </div>
        }
      >
        {certs.length === 0 ? (
          <EmptyState
            icon={<FileCode className="h-5 w-5" />}
            title="No certificates stored"
            desc="Upload a PEM certificate + private key to use it on a site."
          />
        ) : (
          <table className="w-full text-left text-[13px]">
            <thead className="border-b border-[#ebebeb] bg-[#fafafa] font-mono text-[10.5px] uppercase text-[#8f8f8f]">
              <tr>
                <th className="px-4 py-2">Name</th>
                <th className="px-4 py-2">Expires</th>
                <th className="px-4 py-2">Fingerprint</th>
                <th className="px-4 py-2 text-right">Actions</th>
              </tr>
            </thead>
            <tbody className="divide-y divide-[#ebebeb]">
              {certs.map((c) => {
                const daysLeft = Math.floor((Number(c.expiry_epoch || 0) * 1000 - Date.now()) / 86400_000);
                const expiring = daysLeft <= 14;
                return (
                  <tr key={c.id} className="hover:bg-[#fafafa]">
                    <td className="px-4 py-2.5">
                      <div className="flex items-center gap-1.5 font-medium">
                        {c.name}
                        {c.acme && <Badge tone="ok">ACME</Badge>}
                      </div>
                      <div className="font-mono text-[11px] text-[#8f8f8f]">
                        {c.domains && c.domains.length ? c.domains.join(', ') : c.cert_path}
                      </div>
                    </td>
                    <td className="px-4 py-2.5">
                      <Badge tone={expiring ? 'warn' : 'ok'}>{fmtTime(c.expiry_epoch)}</Badge>
                      <div className="mt-1 text-[11px] text-[#8f8f8f]">
                        {daysLeft < 0 ? `expired ${-daysLeft}d ago` : `${daysLeft}d left`}
                        {c.acme ? ' · auto-renew' : ''}
                      </div>
                    </td>
                    <td className="px-4 py-2.5 font-mono text-[11px] text-[#8f8f8f]">
                      {(c.fingerprint_sha256 || '').slice(0, 16)}…
                    </td>
                    <td className="px-4 py-2.5 text-right">
                      <div className="inline-flex gap-1.5">
                        {c.acme && (
                          <Button size="sm" disabled={!!renewing} onClick={() => renew(c.id)}>
                            {renewing === c.id ? 'Renewing...' : 'Renew'}
                          </Button>
                        )}
                        <Button
                          size="sm"
                          variant="danger"
                          onClick={() =>
                            onConfirm({
                              title: 'Delete certificate',
                              message: `Delete certificate ${c.name}?`,
                              onConfirm: async () => {
                                try {
                                  await sitesApi.deleteCert(c.id);
                                  toast('Certificate deleted');
                                  onReloadCerts();
                                } catch (e: unknown) {
                                  toast(errMsg(e), 'err');
                                }
                              },
                            })
                          }
                        >
                          <Trash2 className="h-3.5 w-3.5" />
                        </Button>
                      </div>
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        )}
      </Panel>

      <Modal
        open={certOpen}
        title="Upload TLS Certificate"
        onClose={() => setCertOpen(false)}
        footer={
          <>
            <Button onClick={() => setCertOpen(false)}>Cancel</Button>
            <Button
              variant="primary"
              onClick={async () => {
                try {
                  await sitesApi.uploadCert(certForm);
                  toast('Certificate stored');
                  setCertOpen(false);
                  setCertForm(EMPTY_CERT);
                  onReloadCerts();
                } catch (e: unknown) {
                  toast(errMsg(e), 'err');
                }
              }}
            >
              Upload
            </Button>
          </>
        }
      >
        <div className="space-y-3">
          <input value={certForm.name} onChange={(e) => setCertForm({ ...certForm, name: e.target.value })} placeholder="Certificate name" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 text-[12.5px]" />
          <textarea value={certForm.cert_pem} onChange={(e) => setCertForm({ ...certForm, cert_pem: e.target.value })} rows={5} placeholder="-----BEGIN CERTIFICATE-----" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[11px]" />
          <textarea value={certForm.key_pem} onChange={(e) => setCertForm({ ...certForm, key_pem: e.target.value })} rows={5} placeholder="-----BEGIN PRIVATE KEY-----" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[11px]" />
          <p className="text-[11.5px] text-[#8f8f8f]">The key is stored on this host only (0600) and never returned by the API.</p>
        </div>
      </Modal>

      <Modal
        open={acmeOpen}
        title="Issue Certificate - Let's Encrypt"
        onClose={() => setAcmeOpen(false)}
        footer={
          <>
            <Button onClick={() => setAcmeOpen(false)}>Close</Button>
            <Button
              variant="primary"
              disabled={acmeBusy}
              onClick={async () => {
                const domains = acmeForm.domains.split(/[\s,]+/).map((s) => s.trim()).filter(Boolean);
                if (domains.length === 0) { toast('Enter at least one domain', 'err'); return; }
                if (!acmeAccount?.email) { toast('Save an ACME account email first', 'err'); return; }
                setAcmeBusy(true);
                try {
                  const r = await sitesApi.issueAcme({
                    domains,
                    challenge: acmeForm.challenge,
                    staging: acmeForm.staging,
                    site_id: acmeForm.site_id || undefined,
                  });
                  toast(r?.applied?.ok ? 'Issued and applied to site' : `Issued for ${domains.join(', ')}`);
                  setAcmeOpen(false);
                  onReloadAll();
                } catch (e: unknown) {
                  toast(errMsg(e), 'err');
                } finally {
                  setAcmeBusy(false);
                }
              }}
            >
              {acmeBusy ? 'Issuing…' : 'Issue Certificate'}
            </Button>
          </>
        }
      >
        <div className="space-y-3">
          <div className="rounded-[8px] border border-[#ebebeb] bg-[#fafafa] p-3">
            <div className="mb-2 flex items-center justify-between">
              <span className="text-[12px] font-medium text-[#4d4d4d]">ACME account</span>
              <Badge tone={acmeAccount?.email ? 'ok' : 'warn'}>{acmeAccount?.email ? 'registered' : 'email needed'}</Badge>
            </div>
            <div className="flex gap-2">
              <input value={acmeForm.email || acmeAccount?.email || ''} onChange={(e) => setAcmeForm({ ...acmeForm, email: e.target.value })} placeholder="ops@example.com" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-1.5 text-[12.5px]" />
              <Button
                size="sm"
                disabled={acmeBusy}
                onClick={async () => {
                  const email = (acmeForm.email || acmeAccount?.email || '').trim();
                  if (!email) { toast('Email required', 'err'); return; }
                  setAcmeBusy(true);
                  try {
                    await sitesApi.saveAcmeAccount(email, acmeForm.staging);
                    toast('ACME account saved');
                    onReloadAcme();
                  } catch (e: unknown) {
                    toast(errMsg(e), 'err');
                  } finally {
                    setAcmeBusy(false);
                  }
                }}
              >
                Save
              </Button>
            </div>
            <p className="mt-1.5 text-[11px] text-[#8f8f8f]">Used only for Let&apos;s Encrypt expiry notices; stored in the panel config.</p>
          </div>
          <label className="block">
            <span className="mb-1 block text-[12px] font-medium text-[#4d4d4d]">Domains (first = primary)</span>
            <input value={acmeForm.domains} onChange={(e) => setAcmeForm({ ...acmeForm, domains: e.target.value })} placeholder="example.com www.example.com" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12.5px]" />
          </label>
          <div className="grid grid-cols-2 gap-3">
            <label className="block">
              <span className="mb-1 block text-[12px] font-medium text-[#4d4d4d]">Challenge</span>
              <select value={acmeForm.challenge} onChange={(e) => setAcmeForm({ ...acmeForm, challenge: e.target.value })} className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 text-[12.5px]">
                <option value="http-01">HTTP-01 (needs port 80)</option>
                <option value="dns-01">DNS-01 (Cloudflare)</option>
              </select>
            </label>
            <label className="block">
              <span className="mb-1 block text-[12px] font-medium text-[#4d4d4d]">Apply to site (optional)</span>
              <select value={acmeForm.site_id} onChange={(e) => setAcmeForm({ ...acmeForm, site_id: e.target.value })} className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 text-[12.5px]">
                <option value="">Store only</option>
                {sites.map((s) => (
                  <option key={s.id} value={s.id}>{s.name}</option>
                ))}
              </select>
            </label>
          </div>
          <label className="flex items-center gap-2 text-[12.5px] text-[#4d4d4d]">
            <input type="checkbox" checked={acmeForm.staging} onChange={(e) => setAcmeForm({ ...acmeForm, staging: e.target.checked })} />
            Use Let&apos;s Encrypt staging (safe for testing)
          </label>
          <p className="text-[11.5px] leading-relaxed text-[#8f8f8f]">
            Uses OpenSSL for keys and the existing Cloudflare API config for DNS-01. The issued cert and key are stored in the encrypted panel cert store (0600).
          </p>
        </div>
      </Modal>
    </div>
  );
}
