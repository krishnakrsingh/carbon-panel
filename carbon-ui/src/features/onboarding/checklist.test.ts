import { describe, expect, it } from 'vitest';
import {
  checklistProgress,
  deriveChecklist,
  type ChecklistState,
} from './checklist';

const ALL_FALSE: ChecklistState = {
  hasToken: false,
  hasDeployment: false,
  hasBackup: false,
  hasRecoveryPoint: false,
};

const ALL_TRUE: ChecklistState = {
  hasToken: true,
  hasDeployment: true,
  hasBackup: true,
  hasRecoveryPoint: true,
};

describe('deriveChecklist', () => {
  it('returns exactly four ordered steps with valid page targets', () => {
    const items = deriveChecklist(ALL_FALSE);
    expect(items).toHaveLength(4);
    expect(items.map((i) => i.id)).toEqual([
      'hasToken',
      'hasDeployment',
      'hasBackup',
      'hasRecoveryPoint',
    ]);
    expect(items.map((i) => i.ctaPage)).toEqual(['agents', 'deploys', 'backups', 'recovery']);
    for (const item of items) {
      expect(item.label.length).toBeGreaterThan(0);
      expect(item.hint.length).toBeGreaterThan(0);
      expect(item.ctaLabel.length).toBeGreaterThan(0);
    }
  });

  it('marks every step incomplete for an empty state', () => {
    const items = deriveChecklist(ALL_FALSE);
    expect(items.every((i) => i.done === false)).toBe(true);
    expect(checklistProgress(items)).toEqual({ done: 0, total: 4 });
  });

  it('marks every step complete for a fully set-up state', () => {
    const items = deriveChecklist(ALL_TRUE);
    expect(items.every((i) => i.done === true)).toBe(true);
    expect(checklistProgress(items)).toEqual({ done: 4, total: 4 });
  });

  it('reflects a partial state and counts only completed rows', () => {
    const items = deriveChecklist({
      ...ALL_FALSE,
      hasToken: true,
      hasBackup: true,
    });
    expect(items.map((i) => i.done)).toEqual([true, false, true, false]);
    const progress = checklistProgress(items);
    expect(progress).toEqual({ done: 2, total: 4 });

    // The derived rows stay aligned with their input flags.
    expect(items[0]?.done).toBe(true);
    expect(items[1]?.done).toBe(false);
    expect(items[2]?.done).toBe(true);
    expect(items[3]?.done).toBe(false);
  });

  it('treats truthy/falsy input defensively', () => {
    const items = deriveChecklist({
      hasToken: 1 as unknown as boolean,
      hasDeployment: 0 as unknown as boolean,
      hasBackup: true,
      hasRecoveryPoint: false,
    });
    expect(items.map((i) => i.done)).toEqual([true, false, true, false]);
  });
});
