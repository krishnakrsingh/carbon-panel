import { describe, expect, it } from 'vitest';
import { APP_LOGOS } from '../components/AppLogo';
import { fmtBytes } from './api';

describe('APP_LOGOS', () => {
  it('bundles all 44 App Store logos as local /logos/*.svg paths', () => {
    const entries = Object.entries(APP_LOGOS);
    expect(entries.length).toBeGreaterThanOrEqual(44);
    for (const [id, path] of entries) {
      expect(id.length).toBeGreaterThan(0);
      expect(path.startsWith('/logos/')).toBe(true);
      expect(path.endsWith('.svg')).toBe(true);
    }
  });
});

describe('fmtBytes', () => {
  it('formats zero, bytes, KB, MB, and GB cleanly', () => {
    expect(fmtBytes(0)).toBe('0 B');
    expect(fmtBytes(512)).toBe('512 B');
    expect(fmtBytes(1024)).toBe('1.0 KB');
    expect(fmtBytes(1024 * 1024)).toBe('1.0 MB');
    expect(fmtBytes(1024 * 1024 * 1024)).toBe('1.0 GB');
  });
});
