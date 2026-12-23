import { describe, expect, it } from 'vitest';
import type { CopierSettings } from '../api/types';
import { followerSummary, toFormValues, toSettings } from './Followers';

describe('copy settings form mapping', () => {
  const settings: CopierSettings = {
    sets: [
      {
        name: null,
        master: 1,
        followers: [
          { login: 2, enabled: true, multiplier: 0.5, sl_tp_mode: 'absolute', max_slippage_pips: null, missed_trade_max_pips: 4, max_lots: 2, account_size: 100000, daily_loss_limit_pct: 5, max_loss_limit_pct: 10, loss_guard_buffer_pct: 1, max_open_positions: 3, symbols: ['EURUSD'] },
          { login: 3, enabled: false, multiplier: 1, sl_tp_mode: 'relative', max_slippage_pips: 3, missed_trade_max_pips: null, max_lots: null, account_size: null, daily_loss_limit_pct: null, max_loss_limit_pct: 10, loss_guard_buffer_pct: 0.5, max_open_positions: null, symbols: null },
        ],
      },
      {
        name: 'Swing',
        master: 4,
        followers: [{ login: 5, enabled: true, multiplier: 2, sl_tp_mode: 'relative', max_slippage_pips: 3, missed_trade_max_pips: 3, max_lots: null, account_size: null, daily_loss_limit_pct: 5, max_loss_limit_pct: 10, loss_guard_buffer_pct: 1, max_open_positions: null, symbols: null }],
      },
    ],
    names: { '1': 'FTMO 10k', '2': 'Funded 100k', '4': 'Swing master', '9': 'Old account' },
  };

  it('round-trips several sets, including names of accounts not in a set', () => {
    const values = toFormValues(settings);
    expect(values.sets.map((s) => [s.master, s.masterName, s.name])).toEqual([
      ['1', 'FTMO 10k', ''],
      ['4', 'Swing master', 'Swing'],
    ]);
    expect(values.sets[0].followers[0].name).toBe('Funded 100k');
    expect(values.sets[0].followers[1].name).toBe('');
    expect(values.otherNames).toEqual({ '9': 'Old account' });
    expect(toSettings(values)).toEqual(settings);
  });

  it('turns empty fields into "no limit", trims names and normalises symbols', () => {
    const values = toFormValues(settings);
    const [a, b] = values.sets[0].followers;
    a.maxLots = '';
    a.maxSlippage = '';
    a.symbols = [' eurusd ', 'xauusd'];
    b.multiplier = '2.5';
    b.name = '  Swing 50k  ';
    values.sets[0].masterName = '';
    values.sets[1].name = '   ';
    const out = toSettings(values);
    expect(out.sets[0].followers[0]).toMatchObject({ max_lots: null, max_slippage_pips: null, symbols: ['EURUSD', 'XAUUSD'] });
    expect(out.sets[0].followers[1].multiplier).toBe(2.5);
    expect(out.sets[1].name).toBeNull();
    expect(out.names).toEqual({ '2': 'Funded 100k', '3': 'Swing 50k', '4': 'Swing master', '9': 'Old account' });
    a.symbols = [];
    expect(toSettings(values).sets[0].followers[0].symbols).toBeNull();
  });

  it('summarises the settings that are not in the table', () => {
    const [a, b] = toFormValues(settings).sets[0].followers;
    expect(followerSummary(a)).toBe('any slippage · daily 5% · max 10% · ≤ 2 lots · ≤ 3 positions · 1 symbol');
    expect(followerSummary(b)).toBe('≤ 3 pips slippage · no daily limit · max 10%');
  });

  it('starts empty without saved settings', () => {
    expect(toFormValues(null)).toEqual({ sets: [], otherNames: {} });
  });
});
