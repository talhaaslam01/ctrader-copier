import { describe, expect, it } from 'vitest';
import type { CopierSettings } from '../api/types';
import { toFormValues, toSettings } from './Followers';

describe('copy settings form mapping', () => {
  const settings: CopierSettings = {
    master: 1,
    followers: [
      { login: 2, enabled: true, multiplier: 0.5, sl_tp_mode: 'absolute', max_slippage_pips: null, missed_trade_max_pips: 4, max_lots: 2, account_size: 100000, daily_loss_limit_pct: 5, max_loss_limit_pct: 10, loss_guard_buffer_pct: 1, max_open_positions: 3, symbols: ['EURUSD'] },
      { login: 3, enabled: false, multiplier: 1, sl_tp_mode: 'relative', max_slippage_pips: 3, missed_trade_max_pips: null, max_lots: null, account_size: null, daily_loss_limit_pct: null, max_loss_limit_pct: 10, loss_guard_buffer_pct: 0.5, max_open_positions: null, symbols: null },
    ],
    names: { '1': 'FTMO 10k', '2': 'Funded 100k', '9': 'Old account' },
  };

  it('round-trips settings, including names of accounts not in the form', () => {
    const values = toFormValues(settings);
    expect(values.masterName).toBe('FTMO 10k');
    expect(values.followers[0].name).toBe('Funded 100k');
    expect(values.followers[1].name).toBe('');
    expect(values.otherNames).toEqual({ '9': 'Old account' });
    expect(toSettings(values)).toEqual(settings);
  });

  it('turns empty fields into "no limit", trims names and normalises symbols', () => {
    const values = toFormValues(settings);
    values.followers[0].maxLots = '';
    values.followers[0].maxSlippage = '';
    values.followers[0].symbols = [' eurusd ', 'xauusd'];
    values.followers[1].multiplier = '2.5';
    values.followers[1].name = '  Swing 50k  ';
    values.masterName = '';
    const out = toSettings(values);
    expect(out.followers[0]).toMatchObject({ max_lots: null, max_slippage_pips: null, symbols: ['EURUSD', 'XAUUSD'] });
    expect(out.followers[1].multiplier).toBe(2.5);
    expect(out.names).toEqual({ '2': 'Funded 100k', '3': 'Swing 50k', '9': 'Old account' });
    values.followers[0].symbols = [];
    expect(toSettings(values).followers[0].symbols).toBeNull();
  });

  it('starts empty without saved settings', () => {
    expect(toFormValues(null)).toEqual({ master: null, masterName: '', followers: [], otherNames: {} });
  });
});
