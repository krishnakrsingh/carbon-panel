import { describe, expect, it, vi, afterEach } from 'vitest';
import { api, ApiError, errMsg, setAuthExpiredHandler } from './api';

afterEach(() => {
  vi.unstubAllGlobals();
});

describe('lib/api', () => {
  it('throws typed ApiError with status and structured data', async () => {
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(new Response(
      JSON.stringify({ error: 'totp required', totp_required: true }),
      { status: 403, headers: { 'content-type': 'application/json' } },
    )));
    await expect(api('/api/auth/login', { method: 'POST' })).rejects.toMatchObject({
      name: 'ApiError',
      status: 403,
      message: 'totp required',
      data: { error: 'totp required', totp_required: true },
    });
    expect(new ApiError('boom', 500, null)).toBeInstanceOf(Error);
  });

  it('invokes auth-expired handler on 401 for protected routes', async () => {
    const expired = vi.fn();
    setAuthExpiredHandler(expired);
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(new Response('unauthorized', { status: 401 })));
    await expect(api('/api/sites')).rejects.toThrow('Session expired');
    expect(expired).toHaveBeenCalledTimes(1);
  });

  it('extracts message safely from unknown errors', () => {
    expect(errMsg(new Error('nope'))).toBe('nope');
    expect(errMsg('plain')).toBe('plain');
    expect(errMsg({}, 'fallback')).toBe('fallback');
  });
});
