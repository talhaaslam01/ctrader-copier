import { describe, expect, it } from 'vitest';
import type { CopierSettings } from '../api/types';
import { toFormValues, toSettings } from './Followers';

describe('copy settings form mapping', () => {
  const settings: CopierSettings = {
    master: 1,
    followers: [
      { login: 2, enabled: true, multiplier: 0.5, sl_tp_mode: 'absolute', max_slippage_pips: null, max_lots: 2, symbols: ['EURUSD'] },
      { login: 3, enabled: false, multiplier: 1, sl_tp_mode: 'relative', max_slippage_pips: 3, max_lots: null, symbols: null },
    ],
  };

  it('round-trips settings through the form', () => {
    expect(toSettings(toFormValues(settings))).toEqual(settings);
  });

  it('turns empty fields into "no limit" and normalises symbols', () => {
    const values = toFormValues(settings);
    values.followers[0].maxLots = '';
    values.followers[0].maxSlippage = '';
    values.followers[0].symbols = [' eurusd ', 'xauusd'];
    values.followers[1].multiplier = '2.5';
    const out = toSettings(values);
    expect(out.followers[0]).toMatchObject({ max_lots: null, max_slippage_pips: null, symbols: ['EURUSD', 'XAUUSD'] });
    expect(out.followers[1].multiplier).toBe(2.5);
    values.followers[0].symbols = [];
    expect(toSettings(values).followers[0].symbols).toBeNull();
  });

  it('starts empty without saved settings', () => {
    expect(toFormValues(null)).toEqual({ master: null, followers: [] });
  });
});
