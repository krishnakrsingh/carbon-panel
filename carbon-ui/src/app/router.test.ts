import { describe, expect, it } from 'vitest';
import { pageToPath, pathToPage } from './router';

describe('app/router', () => {
  it('maps root and trailing slashes cleanly', () => {
    expect(pathToPage('/')).toBe('overview');
    expect(pathToPage('/sites/')).toBe('sites');
    expect(pathToPage('/domains')).toBe('tunnels');
    expect(pathToPage('/does-not-exist')).toBe('overview');
  });

  it('round-trips every page path', () => {
    const pages = ['overview', 'sites', 'apps', 'containers', 'databases', 'deploys', 'tunnels', 'settings'] as const;
    for (const p of pages) {
      expect(pathToPage(pageToPath(p))).toBe(p);
    }
  });
});
