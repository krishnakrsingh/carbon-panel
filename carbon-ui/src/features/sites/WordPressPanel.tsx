import React, { useState } from 'react';
import { Globe, Plus } from 'lucide-react';
import { errMsg, fmtTime } from '../../lib/api';
import { Badge, Button, EmptyState, Modal, Panel } from '../../components/UI';
import { sitesApi, type WordPressSite } from './api';

export function WordPressPanel({
  wpSites,
  onReload,
  toast,
}: {
  wpSites: WordPressSite[];
  onReload: () => void;
  toast: (m: string, k?: 'ok' | 'err') => void;
}) {
  const [wpOpen, setWpOpen] = useState(false);
  const [wpBusy, setWpBusy] = useState(false);
  const [wpForm, setWpForm] = useState({
    domain: '',
    title: '',
    admin_user: 'admin',
    admin_password: '',
    admin_email: '',
    with_ssl: false,
  });

  return (
    <>
      <Panel
        title="Managed WordPress"
        className="mb-4"
        actions={
          <Button size="sm" variant="primary" disabled={wpBusy} onClick={() => setWpOpen(true)}>
            <Plus className="h-3.5 w-3.5" /> Provision WordPress
          </Button>
        }
      >
        {wpSites.length === 0 ? (
          <EmptyState
            icon={<Globe className="h-5 w-5" />}
            title="No WordPress sites"
            desc="Provision a one-click WordPress + MariaDB install with optional SSL."
          />
        ) : (
          <div className="divide-y divide-[#ebebeb]">
            {wpSites.map((w) => (
              <div key={w.domain} className="flex flex-wrap items-center gap-3 px-4 py-3">
                <div className="min-w-0 flex-1">
                  <div className="text-[13px] font-medium">
                    {w.domain} {w.ssl && <Badge tone="ok">SSL</Badge>}{' '}
                    {!w.site_present && <Badge tone="warn">site missing</Badge>}
                  </div>
                  <div className="font-mono text-[11px] text-[#8f8f8f]">
                    stack {w.stack} · port {w.port} · admin {w.admin_user} · since {fmtTime(w.created_epoch)}
                  </div>
                </div>
                <a className="text-[12.5px] text-blue-600 hover:underline" href={w.wp_admin_url} target="_blank" rel="noreferrer">
                  WP Admin
                </a>
                <Button
                  size="sm"
                  disabled={wpBusy}
                  onClick={async () => {
                    setWpBusy(true);
                    try {
                      await sitesApi.setWordPressMaintenance(w.domain, true);
                      toast(`Maintenance on for ${w.domain}`);
                    } catch (e: unknown) {
                      toast(errMsg(e), 'err');
                    } finally {
                      setWpBusy(false);
                    }
                  }}
                >
                  Maintenance On
                </Button>
                <Button
                  size="sm"
                  disabled={wpBusy}
                  onClick={async () => {
                    setWpBusy(true);
                    try {
                      await sitesApi.setWordPressMaintenance(w.domain, false);
                      toast(`Maintenance off for ${w.domain}`);
                    } catch (e: unknown) {
                      toast(errMsg(e), 'err');
                    } finally {
                      setWpBusy(false);
                    }
                  }}
                >
                  Off
                </Button>
                <Button
                  size="sm"
                  disabled={wpBusy}
                  onClick={async () => {
                    setWpBusy(true);
                    try {
                      await sitesApi.updateWordPressCore(w.domain);
                      toast(`WordPress core updated for ${w.domain}`);
                    } catch (e: unknown) {
                      toast(errMsg(e), 'err');
                    } finally {
                      setWpBusy(false);
                    }
                  }}
                >
                  Update Core
                </Button>
                <Button
                  size="sm"
                  variant="danger"
                  disabled={wpBusy}
                  onClick={async () => {
                    setWpBusy(true);
                    try {
                      await sitesApi.deleteWordPress(w.domain);
                      toast(`WordPress torn down for ${w.domain} (data volumes kept)`);
                      onReload();
                    } catch (e: unknown) {
                      toast(errMsg(e), 'err');
                    } finally {
                      setWpBusy(false);
                    }
                  }}
                >
                  Tear Down
                </Button>
              </div>
            ))}
          </div>
        )}
      </Panel>
      <Modal
        open={wpOpen}
        title="Provision WordPress"
        onClose={() => setWpOpen(false)}
        footer={
          <>
            <Button onClick={() => setWpOpen(false)}>Cancel</Button>
            <Button
              variant="primary"
              disabled={wpBusy}
              onClick={async () => {
                setWpBusy(true);
                try {
                  const r = await sitesApi.provisionWordPress({
                    ...wpForm,
                    title: wpForm.title.trim() || undefined,
                  });
                  toast(r.warning ? `WordPress live at ${r.url} — ${r.warning}` : `WordPress live at ${r.url}`, r.warning ? 'err' : 'ok');
                  setWpOpen(false);
                  onReload();
                } catch (e: unknown) {
                  toast(errMsg(e), 'err');
                } finally {
                  setWpBusy(false);
                }
              }}
            >
              {wpBusy ? 'Provisioning…' : 'Provision'}
            </Button>
          </>
        }
      >
        <div className="space-y-3">
          {([
            ['domain', 'Domain (e.g. blog.example.com)'],
            ['title', 'Site title (optional)'],
            ['admin_user', 'Admin username'],
            ['admin_password', 'Admin password'],
            ['admin_email', 'Admin email'],
          ] as const).map(([k, label]) => (
            <label key={k} className="block">
              <span className="mb-1 block text-[12px] font-medium text-[#4d4d4d]">{label}</span>
              <input
                type={k === 'admin_password' ? 'password' : 'text'}
                value={wpForm[k]}
                onChange={(e) => setWpForm({ ...wpForm, [k]: e.target.value })}
                className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12.5px]"
              />
            </label>
          ))}
          <label className="flex cursor-pointer items-center gap-2 text-[12.5px]">
            <input
              type="checkbox"
              checked={wpForm.with_ssl}
              onChange={(e) => setWpForm({ ...wpForm, with_ssl: e.target.checked })}
            />
            Issue HTTPS certificate via ACME (HTTP-01) right after provisioning
          </label>
          <p className="text-[11.5px] text-[#8f8f8f]">
            Creates a WordPress + MariaDB compose stack on a loopback port, installs via WP-CLI, and publishes the domain in nginx. Database passwords are generated and stored only in the stack .env.
          </p>
        </div>
      </Modal>
    </>
  );
}
